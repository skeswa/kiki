# Architecture

This chapter explains the shape of the implementation: which programs exist, what each one owns, and how they talk to each other.

The earlier chapters define behavior. This architecture must enforce those rules across every program. That includes privileged operations, the ones that need special authority (see [Authority](../04-authority.md#credential-and-capability-classes)).

Read in this order:

1. [Crate layout](crates.md)
2. [Daemon](daemon.md)
3. [Terminal runtime](terminal-runtime.md)
4. [gRPC service](grpc.md)
5. [State schema](schema.md)
6. [Op-log watcher](op-log-watcher.md)
7. [Harness adapter](harness-adapter.md)
8. [Remote access through profiles (after v1)](remote-access.md)

The architectural rule is simple: [`kkd`](../appendix-a-glossary.md#kkd) owns behavior; clients observe and request. `kkd` is the kiki [daemon](../appendix-a-glossary.md#ext-daemon), a program that runs in the background. A client is any program that asks `kkd` to do something.

All of these clients use the same [service contract](grpc.md), the fixed set of requests that `kkd` answers:

- [`kk`](../appendix-a-glossary.md#kk), the command-line program;
- the [pane launcher](../appendix-a-glossary.md#pane-launcher), which starts the program in each terminal kiki sets up;
- [`kk-hook`](../appendix-a-glossary.md#kk-hook), a [stateless](../appendix-a-glossary.md#ext-stateless) client that a coding agent's program runs at set moments, and that makes one call per run;
- the [overlay](../appendix-a-glossary.md#overlay-tui), an interactive screen drawn by `kk`;
- the optional [`ui` pane](../appendix-a-glossary.md#ui-role-pane);
- future UIs.

kiki is [headless](../appendix-a-glossary.md#headless): it works with no screen open and no person present. The `kk` command-line program and this service contract are the complete surface. The overlay and the `ui` [pane](../appendix-a-glossary.md#ext-pane) are views: anything they show, a `kk` command [prints with `--json`](../09-commands.md#output-for-scripts). A script or a continuous-integration ([CI](../appendix-a-glossary.md#ext-ci)) job is one more client. It runs `kk` with an [automation credential](../appendix-a-glossary.md#automation-credential), and an activated [automation policy](../appendix-a-glossary.md#automation-policy) decides which [plans](../appendix-a-glossary.md#plan-digest) it may run with no human confirming them. See [Authority](../04-authority.md#automation-policy).

Terminals work like this:

- Terminals are hosted by a [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). [Rex](../appendix-a-glossary.md#rex) is the [terminal multiplexer](../appendix-a-glossary.md#ext-terminal-multiplexer) kiki uses.
- `kkd` starts that server as its own [service-manager](../appendix-a-glossary.md#ext-service-manager) unit. (A service manager, such as [launchd](../appendix-a-glossary.md#ext-launchd) or [systemd](../appendix-a-glossary.md#ext-systemd), runs background programs. A unit is one job it runs.) So the server and the [agents](../appendix-a-glossary.md#ext-agent) keep running when `kkd` crashes, restarts, or is upgraded. On a host with no service manager, `kkd --foreground` starts it as a detached process instead, one that is not tied to `kkd`'s own life. See [Daemon](daemon.md#lifecycle).
- The server runs with zero attached clients. In this list a client is a [viewer](terminal-runtime.md#topology) of the terminals. No command, lifecycle step, or [safety proof](terminal-runtime.md#process-supervision) needs one.
- `kkd` drives that server through [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime).
- A person looks at the terminals through the [kiki client](../appendix-a-glossary.md#kiki-client), which [`kk attach`](../09-commands.md#kk-attach) opens. It is part of `kk`, draws in the caller's own terminal, and is a client of the Rex server. The [Rex app](../appendix-a-glossary.md#rex-app) is an optional native viewer, Rex's own.
- Which terminal a human is looking at belongs to each kiki client. `kk` requests it through [`TerminalClient`](../appendix-a-glossary.md#terminalclient), and `kkd` [relays](../appendix-a-glossary.md#ext-relay) the request to the client that should move.

## System shape

The diagram below shows the whole system. Read it left to right:

- **Client [processes](../appendix-a-glossary.md#ext-process)** are the programs that people and [agents](../appendix-a-glossary.md#ext-agent) run.
- The clients reach [`kkd`](../appendix-a-glossary.md#kkd) through a [Unix socket](../appendix-a-glossary.md#ext-unix-socket) (a file that two programs on one machine use to talk), using [gRPC](../appendix-a-glossary.md#ext-grpc).
- **`kkd`** holds the parts that make decisions.
- **Persistent state** is the two kinds of [SQLite](../appendix-a-glossary.md#ext-sqlite) database file that `kkd` writes: [one per user and one per repo](schema.md#database-split).
- **External tools** are the programs kiki coordinates: [jj](../appendix-a-glossary.md#ext-jj), [Rex](../appendix-a-glossary.md#rex), the operating system, the agent [harnesses](../appendix-a-glossary.md#harness), and [gh](../appendix-a-glossary.md#ext-gh).

```mermaid
flowchart LR
    subgraph Clients["Client processes"]
        CLI["kk CLI\nkiki client (kk attach): draws terminals,\nthread sidebar, overlay, cards\nTerminalClient: caller-local focus, attach"]
        TUI["kk overlay TUI\n(v1.x)"]
        UiPane["kk ui role pane\n(v1.x, optional)"]
        Launcher["pane launcher\nhidden kk subcommand\ndirect child of every role pane"]
        Hook["kk-hook\nexclusive PreToolUse + PostToolBatch sidecar\nstateless: one call per run"]
        AgentMcp["Agent MCP client\nread-only transcript tools\n(v1.x polish)"]
        FutureUI["future native / web UI"]
    end

    GrpcSock["~/.config/kiki/kkd.sock\ngRPC over unix socket"]
    McpSock["~/.config/kiki/kkd-mcp.sock\nStreamable HTTP MCP over unix socket\n(v1.x polish)"]
    AdminCred["~/.config/kiki/admin-cred\nbootstrap / broker enrollment / automation setup only"]
    AutoCred["~/.config/kiki/automation/<name>.cred\nread by kk for scripts and CI\nnever given to a harness, hook, or pane"]
    Broker["enrolled foreground broker\nbegin + display + confirm"]
    Approval["one-shot approval\nHumanApproval or PolicyApproval\nmethod + target + argument + plan digest"]
    HookCred["~/.config/kiki/repos/<repo_id>/credentials/<thread_id>\nread by kk-hook / pane launcher / ui pane / MCP client"]

    AdminCred -. bootstrap .-> Auth
    CLI -. foreground confirmation .-> Broker
    TUI -. foreground confirmation .-> Broker
    Broker -. issues after persisted challenge .-> Approval
    Auth -. issues when the active policy allows the plan .-> Approval
    AutoCred -. read .-> CLI
    HookCred -. read .-> Hook
    HookCred -. read .-> Launcher
    HookCred -. read .-> UiPane
    HookCred -. read .-> AgentMcp
    CLI --> GrpcSock
    TUI --> GrpcSock
    UiPane --> GrpcSock
    Launcher --> GrpcSock
    Hook --> GrpcSock
    FutureUI --> GrpcSock
    AgentMcp --> McpSock

    subgraph Daemon["kkd: single user-scoped daemon"]
        Auth["AuthEnforcer + approval broker\nThreadScoped / AutomationScoped\nHumanApproval / PolicyApproval\nautomation policy evaluator\nAdmin bootstrap only"]
        Api["gRPC service\nstable proto contract"]
        McpApi["MCP server\nthread-scoped transcript reads\n(v1.x polish)"]
        Events["server-streaming events"]
        ThreadCtl["ThreadController per thread\nworkspace + terminal group + harness lifecycle"]
        TermRt["TerminalRuntime\nensure server / provision / observe / close / publish"]
        ProcSup["ProcessSupervisor\nidentity, freeze, verified resume and exit,\nholder inventory, orphan scan"]
        Cascade["CascadeOrchestrator\nclassify / reconcile / batch barrier / acknowledge\nin-memory PassThrough cache"]
        Watcher["jj op-log watcher\nexternal op detection"]
        Transcript["ThreadTranscriptStore\nJSONL tail + consented recall\n(v1.x)"]
        Metadata["MetadataLedger + AICompose\nauto-describe / auto-rename\n(v1.x)"]
        Github["GitHub poller / publisher\n(v1.x)"]
        Config["ConfigLoader\nminimal acceptance keys\nfull layering in v1.x"]
    end

    GrpcSock --> Auth --> Api
    McpSock --> Auth --> McpApi
    Api --> Events
    Api --> ThreadCtl
    ThreadCtl --> TermRt
    ThreadCtl --> ProcSup
    Api --> Cascade
    Api --> Transcript
    Api --> Metadata
    Api --> Github
    Api --> Config
    McpApi --> Transcript
    Watcher --> Cascade
    Watcher --> Transcript

    subgraph State["Persistent state"]
        UserDb["~/.config/kiki/state.db\nrepo registry, presenters, Admin credential record,\nautomation policies and credentials,\nterminal servers, unscoped audit"]
        RepoDb["~/.config/kiki/repos/<repo_id>/state.db\nthreads, credentials, audit, transcripts\n(centralized; no state inside the source repo)"]
    end

    Auth --> UserDb
    Approval -. validate and claim .-> Auth
    Auth --> RepoDb
    Api --> UserDb
    Api --> RepoDb
    Transcript --> RepoDb
    Metadata --> RepoDb
    Cascade --> RepoDb
    Watcher --> RepoDb

    subgraph Tools["External tools kk coordinates"]
        Jj["jj / git repo\nworkspaces, bookmarks, op log"]
        Rex["dedicated Rex server\nstarted only by kkd, as its own service-manager unit\nown socket, state directory, and init.lua; restore off\noutlives the terminal application and kkd\nruns with zero attached clients\none terminal group (Rex session) per thread\nrole panes; PTYs, terminal state, layout"]
        OsProc["local OS\nprocesses and workspace holders"]
        Harnesses["Claude Code / Codex\nagent sessions + JSONL"]
        Gh["gh / GitHub\nPRs, CI, review comments"]
        Model["cheap model API\nauto metadata drafts"]
    end

    ThreadCtl --> Jj
    TermRt -- "rex.control.v1 API" --> Rex
    ProcSup --> OsProc
    CLI -. "kiki client: control and data connections" .-> Rex
    Rex -. "direct argv child of each role pane" .-> Launcher
    Launcher -. "agent role: starts as its child\nafter the launch gate opens" .-> Harnesses
    Cascade --> Jj
    Watcher --> Jj
    Transcript --> Harnesses
    Github --> Gh
    Metadata --> Model
```
