# Harness accounts: what was read on 2026-12-07

This run read documentation and asked each harness for the state of its login.
No agent was started, and no login was made or changed.

- Machine: the owner's laptop, macOS 27.2 on arm64
- `claude --version`: `2.1.337 (Claude Code)`
- `codex --version`: `codex-cli 0.174.0`
- Pages were fetched with `curl` on 2026-12-07. Claude Code pages were read as
  Markdown, by adding `.md` to the address.

The [investigation](../../../investigations/2026/2026-12-07-harness-accounts.md)
uses these quotes. Facts from the earlier research session have no receipt here,
because that session kept none.

## Claude Code documentation

### Several accounts

<https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts>

> To stay signed in to multiple accounts at once, such as work and personal
> accounts, give each account its own configuration directory. When you start
> `claude`, set the `CLAUDE_CONFIG_DIR` environment variable to the directory for
> the account you want to use. Each directory has its own settings, session
> history, and claude.ai login or API key.

### Where the login is kept

<https://code.claude.com/docs/en/authentication#credential-management>

> On macOS, credentials are stored in the encrypted macOS Keychain. When the
> Keychain rejects the write, such as when it's locked in an SSH session, Claude
> Code stores your login in `~/.claude/.credentials.json` with file mode `0600`
> instead, the same storage it uses on Linux.

> If you've set the `CLAUDE_CONFIG_DIR` environment variable, Claude Code keeps
> the `.credentials.json` file under that directory instead, including the file
> the macOS fallback writes, and keys the macOS Keychain entry to that directory
> too, so a session with a different `CLAUDE_CONFIG_DIR` reads a different entry.

### When a login ends

<https://code.claude.com/docs/en/authentication#check-when-a-stored-login-ends>

> To see when the claude.ai login you're using ends, run
> `claude auth status --text` in your shell.

> Using Claude Code doesn't extend the login.

### Which credential wins

<https://code.claude.com/docs/en/authentication#authentication-precedence>

The list puts `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY`, `apiKeyHelper`, and
`CLAUDE_CODE_OAUTH_TOKEN` above "Subscription OAuth credentials from `/login`".
Cloud provider variables (`CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`,
`CLAUDE_CODE_USE_FOUNDRY`) come first of all.

### The one-year token

<https://code.claude.com/docs/en/authentication#generate-a-long-lived-token>

> It can't establish Remote Control sessions or fetch claude.ai connectors.

> Bare mode does not read `CLAUDE_CODE_OAUTH_TOKEN`.

### What `.claude.json` holds

<https://code.claude.com/docs/en/settings>

> It holds your account details, MCP server configurations, per-project state
> such as trust decisions, and the global config keys.

### The hook when a turn ends with an error

<https://code.claude.com/docs/en/hooks#stopfailure>

> Runs instead of Stop when the turn ends due to an API error. Claude Code
> ignores the hook's output and exit code

> `error`: Error type: `rate_limit`, `authentication_failed`,
> `oauth_org_not_allowed`, `account_on_hold`, `billing_error`, `invalid_request`,
> `model_not_found`, `server_error`, `max_output_tokens`,
> `cloud_credential_error`, or `unknown`.

The example input has `"error": "rate_limit"`, `"error_details": "429 Too Many
Requests"`, and `"last_assistant_message": "API Error: Rate limit reached"`.

The page's list of fields that every hook receives has no usage or rate-limit
data: `session_id`, `prompt_id`, `transcript_path`, `cwd`, `scratchpad_dir`,
`permission_mode`, `effort`, `hook_event_name`.

### Waiting at a usage limit

<https://code.claude.com/docs/en/interactive-mode#wait-for-a-usage-limit-to-reset>

> When a claude.ai usage limit stops Claude mid-task, Claude Code waits in the
> open session and continues the task on its own after the limit resets.
> Automatic continue is on by default in interactive sessions signed in with a
> claude.ai subscription. Requires Claude Code v2.1.234 or later.

> After three automatic continuations, automatic continue stops

The wait does not start by itself when the reset is more than 24 hours away.
It ends without continuing when "you exit Claude Code: the wait doesn't restart
when you resume the session".

<https://code.claude.com/docs/en/settings-reference#autocontinueatusagelimit>

> Read from user settings, `--settings`, and managed settings only.

<https://code.claude.com/docs/en/hooks#notification>

The `Notification` hook has the types `quota_auto_resume_fired`,
`quota_auto_resume_stale`, and `quota_auto_resume_disabled`. Each fires when a
wait ends. No type is listed for the start of a wait.

### Usage numbers in the status line

<https://code.claude.com/docs/en/statusline#rate-limit-usage>

The status line script receives `rate_limits.five_hour.used_percentage`,
`rate_limits.five_hour.resets_at`, and the same two fields under
`rate_limits.seven_day`.

### Variables a subprocess may inherit

<https://code.claude.com/docs/en/env-vars>

`CLAUDE_CONFIG_DIR` is "ignored in project and local settings". The page lists
`CLAUDE_CONFIG_DIR` among the variables that `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`
removes from subprocesses. It does not say what happens without that setting.
The likely reading is that a shell started by an agent inherits the variable.

Not found on any of the eleven pages read (`authentication`, `env-vars`,
`errors`, `hooks`, `interactive-mode`, `permissions`, `settings`,
`settings-reference`, `statusline`, `troubleshoot-install`, and `iam`, which
serves the same text as `authentication`): `CLAUDE_SECURESTORAGE_CONFIG_DIR`,
`CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG`, and the text "belongs to another account".

## Status commands

Run on the laptop on 2026-12-07. Each prints the state of a login and changes
nothing. Values are left out here, because they name the owner's account.

`claude auth status --json` (Claude Code 2.1.337) exited 0 and printed one
object with these fields: `analyticsDisabled`, `apiProvider`, `authMethod`,
`configDirectory`, `consoleProfileSignInOffered`, `email`, `loggedIn`,
`loginExpiresAt`, `orgId`, `orgName`, `planTier`, `projectsDirectory`,
`storedClaudeAiLogin`, `subscriptionType`.

`codex login status` (Codex 0.174.0) printed one line, `Logged in using
ChatGPT`, with no account name.

## Rex and other machines

Run on the laptop on 2026-12-07 with `rex 0.1.0-preview.25`. `rex hosts --help`
begins:

> List and change your hosts, the other Rex servers you connect to by label.

> To use a host, give its label to --server, as in "rex -S studio session ls".

Only the help text was read. No host was added or contacted.

## Codex documentation

Each `developers.openai.com/codex/...` address below answered with a redirect to
the same page under `learn.chatgpt.com/docs/...`.

<https://developers.openai.com/codex/auth>

> Codex caches login details locally in a plaintext file at `~/.codex/auth.json`
> or in your OS-specific credential store.

`cli_auth_credentials_store` may be `file`, `keyring`, `auto`, or `ephemeral`.
The page has a section "Login on headless devices".

<https://developers.openai.com/codex/auth/ci-cd-auth>

> Use one `auth.json` per runner or per serialized workflow stream. Do not share
> the same file across concurrent jobs or multiple machines.

<https://developers.openai.com/codex/hooks>

The page lists no hook for a turn that ends with an error, and does not mention
a usage limit.

<https://github.com/openai/codex/issues/9634> is titled "Your access token could
not be refreshed because your refresh token was already used".
