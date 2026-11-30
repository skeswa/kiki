# Roadmap

This chapter records deferred features whose design affects v1. Defining their scope now helps keep that work out of the first release.

## v1.x polish

The [v1.x tier](appendix-a-glossary.md#v1-x-polish) is enumerated once, in [Orientation](01-orientation.md). This chapter does not keep a second list. What follows records design boundaries for deferred surfaces that need them. Only the scope ledger can promote a surface into the [acceptance slice](appendix-a-glossary.md#acceptance-slice).

## Terminal runtime

Kiki hosts [threads](appendix-a-glossary.md#thread) in a dedicated local [Rex](appendix-a-glossary.md#rex) server (see [Terminal runtime](13-architecture/terminal-runtime.md)). Rex is a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer): a program that runs many terminals and keeps them alive. A thread is kiki's unit of work.

The items below are deferred. Each is gated: it ships only after the named evidence exists. None of them is implied by Rex already supporting the underlying feature.

| Item                       | What it would add                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Gate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| -------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Live handoff               | Moving a running server's [processes](appendix-a-glossary.md#ext-process) and [PTYs](https://en.wikipedia.org/wiki/Pseudoterminal) to a new Rex server process without restarting [agents](appendix-a-glossary.md#ext-agent). v1 never starts a handoff. After an observed one, it raises [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) and records the new server as unverified; the fix is [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server). | Two things: a documented, stable handoff path in Rex, and a passing test of a handoff under a managed agent. In that test every [binding](appendix-a-glossary.md#terminal-binding) and [incarnation](appendix-a-glossary.md#incarnation) is re-proven rather than assumed.                                                                                                                                                                                                                                                                          |
| Windows                    | Running [`kkd`](appendix-a-glossary.md#kkd), the [dedicated server](appendix-a-glossary.md#dedicated-rex-server), and threads on Windows.                                                                                                                                                                                                                                                                                                                                               | [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor) evidence on Windows for process identity, [freeze](appendix-a-glossary.md#freeze), [verified resume](appendix-a-glossary.md#verified-resume), [holder](appendix-a-glossary.md#holder) inventory, and [verified exit](appendix-a-glossary.md#verified-exit). Rex can run a server on Windows, but that is not this evidence. Kiki's proofs have no Windows evidence yet.                                                                                                             |
| Remote terminal hosting    | A dedicated Rex server, and the threads' processes, on a machine other than the one running `kkd`.                                                                                                                                                                                                                                                                                                                                                                                      | A way to obtain `ProcessSupervisor` proofs on the remote host, because `ProcessSupervisor` must run on the machine that runs the processes. A remote Rex endpoint (a server on another machine) cannot supply kiki's deletion proof. So this waits on the same transport and authentication contract as daemon-to-daemon coordination under [Later architecture](#later-architecture). Until then a person on another machine runs `kk attach` over [SSH](appendix-a-glossary.md#ext-ssh) on the host. v1 does not use Rex's own remote transports. |
| Moving a Rex app           | Asking a [Rex app](appendix-a-glossary.md#rex-app) to show a thread, so that [`kk switch`](09-commands.md#kk-switch) could also move a person who watches through that app. Rex's manual describes a `client.perform` method that asks one named Rex app to act. It works only when that app's Remote Control setting is on, and the setting is off by default. v1 never moves a Rex app; `kk switch` moves kiki clients only.                                                          | Three things: a measurement of `client.perform` on the pinned Rex version, a rule that ties the caller to exactly one Rex app, and a test that no other viewer moves.                                                                                                                                                                                                                                                                                                                                                                               |
| Fork or library extraction | Not planned. Rex is closed source, so kiki cannot fork it or link its code. Kiki uses Rex only from a separate process. It does so through the `rex` executable, the control [API](appendix-a-glossary.md#ext-api), and a generated configuration file.                                                                                                                                                                                                                                 | None. If Rex stops meeting the contract, choosing a different runtime needs a new [decision record](https://github.com/skeswa/kiki/blob/main/journal/decisions/README.md).                                                                                                                                                                                                                                                                                                                                                                          |

No change to Rex is required for v1. Rex is in preview and has no stable release, so every claim kiki relies on must be measured again when the pinned Rex version changes.

The optional requests to Rex below would each replace [adapter](appendix-a-glossary.md#ext-adapter) work that v1 already makes safe on its own. Kiki adopts one only when the server reports it, through the negotiated API revision (the version both sides agreed on) and the method list the server gives. It never adopts one by sending a parameter and inferring support from the absence of an error, because Rex accepts unknown parameters silently.

- **A working request key** on `session.create`. With it, a repeated provisioning call after a lost reply is [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat) at the runtime. Rex's manual describes an `idempotency_key`, but in the tested build two calls with the same key made two [Rex sessions](appendix-a-glossary.md#rex-session). Until then the [journal](appendix-a-glossary.md#lifecycle-journal), launcher reports, and single [gate claim](appendix-a-glossary.md#launch-gate) provide exactly-once effect (the step takes effect one time only).
- **A per-terminal environment option.** With it, the [provision nonce](appendix-a-glossary.md#provision-nonce) and the thread's context variables could be passed to one [pane](appendix-a-glossary.md#ext-pane) instead of travelling in the [pane launcher](appendix-a-glossary.md#pane-launcher)'s arguments and through its gate. Until then every pane inherits the server's [environment](https://en.wikipedia.org/wiki/Environment_variable).
- **[Mutation fence](appendix-a-glossary.md#mutation-fence)** on a [terminal group](appendix-a-glossary.md#terminal-group). With it, a split or new window during freeze is prevented instead of detected. Until then kiki compares the layout revision and the block list before and after, and [drift](appendix-a-glossary.md#approval-drift) forces a retry.
- **Termination receipt** on close, listing what the runtime signalled and what remained. It would be one more input to `ProcessSupervisor`, never a substitute for its OS-level verification.
- **A documented stream start.** A terminal's data stream begins with a snapshot in a binary format that Rex does not document. With a documented format, the [kiki client](appendix-a-glossary.md#kiki-client) could draw its first screen from that snapshot. Until then first paint is an open [acceptance gate](appendix-a-glossary.md#acceptance-gate) in [Terminal runtime](13-architecture/terminal-runtime.md#what-exists-what-kiki-builds-what-is-unproven).
- **[Access tokens](appendix-a-glossary.md#ext-credential).** Today any same-user connection to a Rex server can do everything the server can. Rex's manual says tokens and permissions are planned. They would narrow who can change a terminal group. They would not change [Terminal runtime authority](04-authority.md#terminal-runtime-authority): nothing read from the runtime is authority.

None of these changes a guarantee. Each narrows a window that the adapter already closes by journaling, re-reading the operating system (OS), or [resynchronizing](13-architecture/terminal-runtime.md#observation-and-presentation).

## v2 MCP substrate

[MCP](appendix-a-glossary.md#ext-mcp) (the [Model Context Protocol](https://modelcontextprotocol.io/)) is a standard interface that lets [agents](appendix-a-glossary.md#ext-agent) call tools and read resources. The narrow read-only same-thread [transcript](appendix-a-glossary.md#thread-transcript) MCP surface may ship before v2. Broader MCP behavior waits for a dedicated substrate (a base layer that its features share).

Deferred MCP behavior includes:

- cross-thread agent messages;
- agent-driven [thread](appendix-a-glossary.md#thread) spawning (agents creating threads);
- cross-thread [read resources](04-authority.md#sensitive-reads);
- [causal-chain](appendix-a-glossary.md#causal-chain) tracking;
- [depth, cycle, and branch caps](#causal-chains);
- richer audit surfaces for inter-thread activity.

## MCP identity

[MCP](appendix-a-glossary.md#ext-mcp) uses a separate [unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket). URL paths route requests; [credentials](appendix-a-glossary.md#ext-credential) supply identity. Only the credential grants access.

A thread-scoped credential may read its own [transcript](appendix-a-glossary.md#thread-transcript). A URL such as `/threads/<uuid>` does not authorize the caller to act as that [thread](appendix-a-glossary.md#thread). Authorization is always bound to the credential presented on the request.

When the same-thread transcript MCP surface ships, each call is checked in this order, and the status codes are part of the contract:

1. Credentials that are missing, malformed, revoked, or carry an invalid signature get `Unauthenticated`.
2. Well-formed credentials that are not [`ThreadScoped<T>`](appendix-a-glossary.md#threadscoped-credential) get `PermissionDenied`. Neither reusable Admin authority nor one-shot approvals, [human](appendix-a-glossary.md#human-approval) or [policy](appendix-a-glossary.md#policy-approval), are exposed through the narrow transcript MCP surface.
3. If the request names a thread both in the URL path and in an explicit argument, and the two differ, the request gets `InvalidArgument`.
4. If the credential authorizes thread T and the request asks for thread U, where U is not T, the request gets `PermissionDenied`.

The [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) must not silently re-dispatch (redirect) a request to the thread the credential authorizes. That would hide client bugs and make [audit rows](appendix-a-glossary.md#ext-audit-log) harder to interpret.

## Tool tiers

The v2 substrate divides tools by how much authority they need:

- Same-thread, low-risk tools may be self-acting (the agent uses them on its own), such as setting status or requesting human attention.
- Publish and close may be requested only as intents (requests that do not run by themselves). Those intents stop at the [one-shot approval](04-authority.md#two-phase-foreground-approval) boundary. A human gives that approval at a foreground terminal, or an activated [automation policy](04-authority.md#automation-policy) rule gives it.
- Cross-thread summaries may be auto-allowed only within the [minimal summary policy](appendix-a-glossary.md#repo-summary-read-scope). Sensitive cross-thread reads require a one-shot approval, so they are not autonomous [MCP](appendix-a-glossary.md#ext-mcp) tools unless the owner's activated policy has a [`sensitive-read`](11-configuration.md#operations) rule that accepts the [`cross-thread`](04-authority.md#risk-labels) label.
- Cross-thread posts and agent-driven spawns (new threads) are rate-limited (allowed only so often) and causal-chain tracked.
- Cross-thread close, destroy, publish, and revision rewriting remain unavailable to [agents](appendix-a-glossary.md#ext-agent). An agent request cannot itself satisfy or retain the approval. An MCP [tool call](appendix-a-glossary.md#ext-tool-call) is not a policy [principal](appendix-a-glossary.md#ext-principal), so no automation policy rule approves one. Whether the substrate ever gains a principal kind is a decision for v2.

Destroy is not exposed to agents at all, including on the caller's own [thread](appendix-a-glossary.md#thread).

## Causal chains

Every agent-originated cross-thread post or spawn carries a `causal_chain_id`. A [causal chain](appendix-a-glossary.md#causal-chain) is a paper trail: it records which [agent](appendix-a-glossary.md#ext-agent) action caused which, so runaway agent-to-agent loops can be detected and capped.

Rules:

- an action that a human started begins a fresh chain;
- an agent action caused by an incoming context message inherits that message's chain;
- revisiting a [thread](appendix-a-glossary.md#thread) within the same chain is a cycle, and a cycle quarantines the chain;
- the default depth cap is 5 hops;
- the default branch cap is 4 distinct threads;
- the default spawn cap is 1 agent-driven spawn per minute per parent thread;
- a human reply terminates the chain, and future actions start fresh.

The intended tables are [`causal_chains`](13-architecture/schema.md#v2-only) and `causal_chain_visits`. Both are deferred until the substrate ships.

## Later architecture

Likely later swaps:

- [harness](appendix-a-glossary.md#harness) [adapters](appendix-a-glossary.md#ext-adapter) beyond `claude-code` and `codex`, behind the existing [`Harness`](13-architecture/harness-adapter.md#trait-pair) and [`TranscriptAdapter`](appendix-a-glossary.md#transcriptadapter) [traits](https://doc.rust-lang.org/book/ch10-02-traits.html);
- direct GitHub REST or GraphQL (GitHub's two web [APIs](appendix-a-glossary.md#ext-api)), behind [`GitHubBackend`](13-architecture/crates.md#where-each-named-module-lives);
- jj-lib (the [jj](https://docs.jj-vcs.dev/latest/) library), behind `JjBackend`;
- a native [GUI](appendix-a-glossary.md#ext-gui) (a graphical app), a web dashboard, or remote [clients](appendix-a-glossary.md#ext-client-server) over the same [gRPC](https://grpc.io/) service;
- daemon-to-daemon coordination, so one machine's [`kk`](appendix-a-glossary.md#kk) can observe, and eventually drive, [threads](appendix-a-glossary.md#thread) whose [workspaces](appendix-a-glossary.md#workspace) live on another machine's [`kkd`](appendix-a-glossary.md#kkd).

After v1, the first remote feature will let you list the threads you have
permission to see on each host in a profile. Opening a terminal and running
commands come later, once their access and recovery tests pass. Moving a
running thread or asking another [daemon](appendix-a-glossary.md#ext-daemon) to take on work is a separate step.
See [Remote access through profiles](13-architecture/remote-access.md).
