# State schema

This chapter lists every table kiki keeps, with its columns and [keys](../appendix-a-glossary.md#ext-primary-key). It also lists the rules that the database enforces by itself. Nothing is built yet, so names may still change.

## One database

Kiki keeps its state in one [SQLite](../appendix-a-glossary.md#ext-sqlite) file, `~/.local/share/kiki/state.db`. SQLite is a database that lives in a file, with no server. One file serves every [repo](../appendix-a-glossary.md#ext-repository), and no other program reads it.

Five things live beside it: the [trash](../appendix-a-glossary.md#trash), [recovery copies](../appendix-a-glossary.md#recovery-copy), the generated [Rex](../appendix-a-glossary.md#rex) configuration, generated [harness](../appendix-a-glossary.md#harness) settings, and [account folders](../appendix-a-glossary.md#account-folder). [Paths](../11-configuration.md#paths) says where. The folder is readable only by you, because messages from [agents](../appendix-a-glossary.md#ext-agent) are stored in it.

How kiki opens it:

| Setting                                     | Why                                                                                                                                                        |
| ------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [WAL mode](https://www.sqlite.org/wal.html) | readers do not wait for a writer. WAL means changes go to a side file first                                                                                |
| `synchronous = FULL`, and `fullfsync = ON`  | a saved row survives a power cut, so a [journal](../appendix-a-glossary.md#operations-journal) step is on disk before its effect. The cost is not measured |
| `foreign_keys = ON`                         | a row cannot point at a row that does not exist                                                                                                            |
| `busy_timeout`                              | 200 ms in a [hook](../appendix-a-glossary.md#ext-hook), 5 seconds in a command; a prompt hook tries until its own limit                                    |
| `STRICT` tables                             | a column accepts only its own type                                                                                                                         |

Rules for every writer:

- A write [transaction](../appendix-a-glossary.md#ext-transaction) starts with `BEGIN IMMEDIATE`, stays short, and runs no other program inside.
- A change of state names the state it expects, as in `UPDATE ... WHERE state = 'waiting'`. If no row changed, someone else was first, and the writer reads again. This is a [compare-and-swap](../appendix-a-glossary.md#ext-cas).
- A change and its [event](../appendix-a-glossary.md#event-list) go in the same transaction.
- Only SQLite opens the file. Opening it another way in the same [process](../appendix-a-glossary.md#ext-process) can [drop SQLite's locks](https://www.sqlite.org/howtocorrupt.html). Copies use SQLite's own backup.

Times are whole milliseconds since 1970, in [UTC](https://en.wikipedia.org/wiki/Coordinated_Universal_Time). Ids are [UUIDs](../appendix-a-glossary.md#ext-uuid), stored as text. The word _open_ below means a [thread](../appendix-a-glossary.md#thread) that is not `closed` or `failed`.

## Tables

The [SQL](https://en.wikipedia.org/wiki/SQL) below leaves out `created_at` columns that only record a time.

### `meta`

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
```

It holds `schema_version`, and the time and result of the last [watcher](../appendix-a-glossary.md#watcher) [catch-up](../appendix-a-glossary.md#catch-up), which [`kk watch --status`](../09-commands.md#kk-watch) prints.

### `repos`

```sql
CREATE TABLE repos (
  repo_id         TEXT PRIMARY KEY,
  root_path       TEXT NOT NULL,
  op_heads_path   TEXT NOT NULL,
  unregistered_at INTEGER
) STRICT;
CREATE UNIQUE INDEX one_repo_per_path
  ON repos(op_heads_path) WHERE unregistered_at IS NULL;
```

`root_path` is the main folder. `op_heads_path` is the folder that [catch-up](op-log-watcher.md#reading-jj) lists. Both are full paths with [symlinks](../appendix-a-glossary.md#ext-symlink) resolved.

### `threads`

```sql
CREATE TABLE threads (
  thread_id       TEXT PRIMARY KEY,
  repo_id         TEXT NOT NULL REFERENCES repos,
  slug            TEXT NOT NULL,
  lifecycle       TEXT NOT NULL CHECK (lifecycle IN ('creating','active',
                  'proposed','arrived','closing','closed','failed')),
  arrived_how     TEXT CHECK (arrived_how IN ('folded','landed')),
  parent_id       TEXT,
  created_by      TEXT,
  mode            TEXT NOT NULL CHECK (mode IN ('autonomous','guarded')),
  permissions     TEXT NOT NULL
                  CHECK (permissions IN ('ask','reviewed','unchecked')),
  harness         TEXT NOT NULL CHECK (harness IN ('claude-code','codex')),
  account         TEXT NOT NULL DEFAULT 'default',
  pinned          INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0,1)),
  workspace_name  TEXT NOT NULL,
  workspace_path  TEXT NOT NULL COLLATE NOCASE,
  bookmark        TEXT,
  bookmark_commit TEXT,
  synced_base     TEXT NOT NULL,
  base_change     TEXT NOT NULL,
  tip_commit      TEXT,
  tip_change      TEXT,
  head_commit     TEXT,
  head_change     TEXT,
  unfinished      INTEGER NOT NULL DEFAULT 0,
  unsaved         TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(unsaved)),
  conflicted      INTEGER NOT NULL DEFAULT 0,
  diverged        TEXT,
  landing_seen    TEXT,
  detached_from   TEXT REFERENCES threads(thread_id),
  detached_at_commit TEXT,
  rex_session     TEXT,
  result          TEXT CHECK (json_valid(result)),
  touched_at      INTEGER NOT NULL,
  closed_at       INTEGER,
  UNIQUE (repo_id, thread_id),
  FOREIGN KEY (repo_id, parent_id) REFERENCES threads(repo_id, thread_id),
  FOREIGN KEY (repo_id, created_by) REFERENCES threads(repo_id, thread_id),
  CHECK (parent_id <> thread_id),
  CHECK (lifecycle <> 'arrived' OR arrived_how IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX one_open_slug ON threads(repo_id, slug)
  WHERE lifecycle NOT IN ('closed','failed');
CREATE UNIQUE INDEX one_open_path ON threads(workspace_path)
  WHERE lifecycle NOT IN ('closed','failed');
CREATE UNIQUE INDEX one_open_bookmark ON threads(repo_id, bookmark)
  WHERE lifecycle NOT IN ('closed','failed') AND bookmark IS NOT NULL;
```

- `parent_id` is empty for a [root thread](../appendix-a-glossary.md#root-thread), whose [base](../appendix-a-glossary.md#base) is [trunk](../appendix-a-glossary.md#ext-trunk). `created_by` is empty for the [owner](../appendix-a-glossary.md#owner) and is shown as `owner`. A filled `created_by` makes the thread a [helper](../appendix-a-glossary.md#helper).
- `synced_base` is the exact [commit](../appendix-a-glossary.md#ext-commit) the thread last sat on. `base_change` is its [change id](../appendix-a-glossary.md#ext-change), which stays the same when jj rewrites that commit.
- `tip_*` is the [finished tip](../appendix-a-glossary.md#finished-tip) and `head_*` is the [working revision](../appendix-a-glossary.md#working-revision), both as last seen. `unfinished` counts files of [unfinished work](../appendix-a-glossary.md#unfinished-work), and `unsaved` names the files [jj did not save](../05-cascade.md#saving-before-moving).
- `diverged` holds the reason, or nothing.
- `bookmark_commit` is where kiki last put the [bookmark](../appendix-a-glossary.md#bookmark). If jj shows another place, someone else moved it.
- `landing_seen` is the last trunk commit that [landing detection](../appendix-a-glossary.md#landing-detection) checked against this tip. A new tip clears it, so the check starts again from the base.
- `detached_from` is the old parent of a [detached](../03-threads.md#detaching) thread, and `detached_at_commit` is where its own revisions begin. Revisions below that commit are known, so the thread is not `diverged`.
- `result` holds the last message, finished revisions, and outcome of a child's last turn.
- `account` names the [account](../appendix-a-glossary.md#account) that the next launch uses. It is a name from the [configuration](../11-configuration.md#accounts), so no table lists the accounts.
- A path ignores upper and lower case, because most Mac disks do.

The other [conditions](../03-threads.md#conditions) are worked out from other rows, so they cannot disagree with them. `behind`, `updating`, and `recovery` come from `base_updates`. `blocked` comes from `sessions`. `stale` comes from `touched_at`.

### `sessions`

One row per run of a [harness](../appendix-a-glossary.md#harness).

```sql
CREATE TABLE sessions (
  session_id         TEXT PRIMARY KEY,
  thread_id          TEXT NOT NULL REFERENCES threads,
  attempt            INTEGER NOT NULL,
  account            TEXT NOT NULL DEFAULT 'default',
  reason             TEXT NOT NULL
                     CHECK (reason IN ('new','reopen','restart','wake',
                     'handoff')),
  state              TEXT NOT NULL CHECK (state IN
                     ('planned','claimed','running','ended','failed')),
  pid                INTEGER,
  start_time         INTEGER,
  rex_instance       TEXT,
  rex_block          TEXT,
  prompt_waiting     INTEGER,
  harness_session_id TEXT,
  harness_version    TEXT,
  resume_wake        TEXT REFERENCES wakes(wake_id),
  turn               TEXT CHECK (turn IN ('idle','working','finished','blocked')),
  stop_error         TEXT,
  background         INTEGER,
  last_hook          TEXT,
  last_hook_at       INTEGER,
  deadline           INTEGER NOT NULL,
  ended_at           INTEGER,
  end_reason         TEXT CHECK (end_reason IN
                     ('ended','crashed','server_restart','reboot','failed')),
  UNIQUE (thread_id, attempt),
  CHECK (state NOT IN ('claimed','running')
         OR (pid IS NOT NULL AND start_time IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_live_session ON sessions(thread_id)
  WHERE state IN ('planned','claimed','running');
CREATE UNIQUE INDEX one_row_per_process ON sessions(pid, start_time)
  WHERE state IN ('claimed','running');
```

- `pid` and `start_time` are always used [together](op-log-watcher.md#what-catch-up-looks-at). `start_time` is in microseconds, as the system reports it.
- `turn` feeds the [agent display](../03-threads.md#agent-display). With no live row, a [thread](../appendix-a-glossary.md#thread) shows `blocked` if its last run crashed, else `stopped`. A Rex or machine restart counts as `stopped`.
- A waiting [hook](../appendix-a-glossary.md#ext-hook) sets `turn` to `working` before it [wakes](../appendix-a-glossary.md#wake) its agent, so a woken agent never looks idle.
- `prompt_waiting` is when a prompt hook began to [wait for the thread lock](op-log-watcher.md#locks). A mark older than 120 seconds is ignored.
- `background` is the number of background tasks and [subagents](../appendix-a-glossary.md#ext-subagent) the [hooks](../appendix-a-glossary.md#ext-hook) reported. Empty means unknown, so a batch end is not a [safe moment](../05-cascade.md#safe-moments). For each running subagent, kiki also keeps its `agent_id` and when a hook last carried it, so that it can [count a quiet one as gone](../05-cascade.md#background-tasks-and-subagents). `SessionStart` and `SessionEnd` clear them.
- `rex_instance` names the [Rex](../appendix-a-glossary.md#rex) server, because a terminal id means nothing without it.
- `account` is the [account](../appendix-a-glossary.md#account) that this run used. Counting live rows for each account tells kiki [which one to choose](harness-adapter.md#choosing-an-account).
- `stop_error` is the kind of error that ended the last turn, as [`StopFailure`](harness-adapter.md#blocked-agents) reported it, such as `rate_limit`. The next turn clears it.
- A run with the reason `handoff` continues a conversation under [another account](harness-adapter.md#at-a-usage-limit).

[Launching an agent once](terminal-runtime.md#launching-an-agent-once) explains `planned` and `claimed`.

### `base_updates`

```sql
CREATE TABLE base_updates (
  update_id     TEXT PRIMARY KEY,
  thread_id     TEXT NOT NULL REFERENCES threads,
  shape         TEXT NOT NULL CHECK (shape IN ('move','rewritten')),
  from_commit   TEXT NOT NULL,
  to_commit     TEXT NOT NULL,
  state         TEXT NOT NULL
                CHECK (state IN ('waiting','updating','done','recovery')),
  saved_commit  TEXT,
  recovery_path TEXT,
  changed_paths TEXT CHECK (json_valid(changed_paths)),
  conflicts     TEXT CHECK (json_valid(conflicts)),
  skipped_paths TEXT CHECK (json_valid(skipped_paths)),
  started_at    INTEGER,
  ended_at      INTEGER
) STRICT;
CREATE UNIQUE INDEX one_waiting_update ON base_updates(thread_id)
  WHERE state = 'waiting';
CREATE UNIQUE INDEX one_open_update ON base_updates(thread_id)
  WHERE state IN ('updating','recovery');
```

A [base update](../appendix-a-glossary.md#base-update) waits in one row, and a newer [base](../appendix-a-glossary.md#base) only changes `to_commit`. Once it starts, the next change makes a new waiting row. That row stays waiting while the [thread](../appendix-a-glossary.md#thread) is in [`recovery`](../appendix-a-glossary.md#recovery). An update that is cancelled before anything moved returns to `waiting`, or is deleted if a newer row already waits.

`skipped_paths` holds files that [jj](../appendix-a-glossary.md#ext-jj) left alone because the [workspace](../appendix-a-glossary.md#workspace) has its own file of that name.

### `notes`

```sql
CREATE TABLE notes (
  note_id       TEXT PRIMARY KEY,
  thread_id     TEXT NOT NULL REFERENCES threads,
  kind          TEXT NOT NULL CHECK (kind IN ('update','conflict','recovery',
                'finish','child_result','check_failed','returned','folded',
                'prompt')),
  text          TEXT NOT NULL,
  cause         TEXT NOT NULL,
  wake_id       TEXT REFERENCES wakes,
  attempts      INTEGER NOT NULL DEFAULT 0,
  given_session TEXT REFERENCES sessions(session_id),
  given_at      INTEGER,
  seen_at       INTEGER,
  gave_up_at    INTEGER,
  UNIQUE (thread_id, kind, cause)
) STRICT;
```

A [note](../appendix-a-glossary.md#note) is never sent twice for one reason, because `cause` names the reason. For a conflict it is the base [commit](../appendix-a-glossary.md#ext-commit). For `finish` it is the prompt. For `child_result` it is the child and its turn. For `prompt` it is a new id, so two equal messages are two notes.

A [hook](../appendix-a-glossary.md#ext-hook) adds one to `attempts` and saves, then prints the note. A crash in between wastes one attempt and never repeats the note without end. `seen_at` is set by a later hook from the same session.

### `wakes`

```sql
CREATE TABLE wakes (
  wake_id    TEXT PRIMARY KEY,
  thread_id  TEXT NOT NULL REFERENCES threads,
  state      TEXT NOT NULL
             CHECK (state IN ('waiting','sent','delivered','gave_up')),
  route      TEXT CHECK (route IN ('harness','restart')),
  account    TEXT,
  attempts   INTEGER NOT NULL DEFAULT 0,
  sent_at    INTEGER,
  restart_ok INTEGER,
  ended_at   INTEGER
) STRICT;
CREATE UNIQUE INDEX one_open_wake ON wakes(thread_id)
  WHERE state IN ('waiting','sent');
```

All notes that should [wake](../appendix-a-glossary.md#wake) one [thread](../appendix-a-glossary.md#thread) join one row. Moving it from `waiting` to `sent` is a claim, so two callers cannot both send it. `restart_ok` is the time after which a [restart](harness-adapter.md#starting-a-turn) may happen while Rex.app shows the terminal.

A note that arrives while a wake is `sent` waits for that wake to end. It then gets a new one, unless the turn already showed it.

A filled `account` makes the wake a [handoff](harness-adapter.md#at-a-usage-limit): its route is always `restart`, and the new run uses that [account](../appendix-a-glossary.md#account).

### `arrivals`

```sql
CREATE TABLE arrivals (
  arrival_id    TEXT PRIMARY KEY,
  thread_id     TEXT NOT NULL REFERENCES threads,
  target_id     TEXT REFERENCES threads,
  tip           TEXT NOT NULL,
  base          TEXT NOT NULL,
  state         TEXT NOT NULL CHECK (state IN ('wanted','checking',
                'waiting_approval','ready','moving','arrived','returned')),
  approval      TEXT NOT NULL CHECK (approval IN ('none','human','pr')),
  approved_tip  TEXT,
  approved_by   TEXT,
  pushed_tip    TEXT,
  pr_url        TEXT,
  check_tries   INTEGER NOT NULL DEFAULT 0,
  fold_record   TEXT CHECK (json_valid(fold_record)),
  landed_commit TEXT,
  landed_by     TEXT
                CHECK (landed_by IN ('ancestor','merge','github','owner')),
  reason        TEXT,
  ended_at      INTEGER
) STRICT;
CREATE UNIQUE INDEX one_open_arrival ON arrivals(thread_id)
  WHERE state IN
  ('wanted','checking','waiting_approval','ready','moving');
```

An [arrival](../appendix-a-glossary.md#arrive) is one try to reach the base. An empty `target_id` means [trunk](../appendix-a-glossary.md#ext-trunk). `tip` and `base` are exact [commits](../appendix-a-glossary.md#ext-commit), and [gates](../appendix-a-glossary.md#gate) judge only those. If the [thread](../appendix-a-glossary.md#thread) [rebases](../appendix-a-glossary.md#ext-rebase) cleanly, kiki changes `tip`, `base`, and `approved_tip` together and runs the [checks](../appendix-a-glossary.md#check) again.

`wanted` means the thread is to arrive but has no tip in the gates, for example after a failed check. The next [finished tip](../appendix-a-glossary.md#finished-tip) moves it back to `checking`. `kk close --cancel` makes it `returned`, with a reason. So does a target thread that folds, lands, or closes first. `ready` means every gate passed and the fold waits for the parent's [safe moment](../05-cascade.md#safe-moments). `fold_record` holds the [jj](../appendix-a-glossary.md#ext-jj) [operation ids](../appendix-a-glossary.md#ext-operation) of a [fold](../appendix-a-glossary.md#fold), the parent's old tip, and the helper's tip.

### `arrival_checks`

```sql
CREATE TABLE arrival_checks (
  arrival_id  TEXT NOT NULL REFERENCES arrivals,
  tip         TEXT NOT NULL,
  position    INTEGER NOT NULL,
  try         INTEGER NOT NULL,
  command     TEXT NOT NULL,
  result_file TEXT NOT NULL,
  state       TEXT NOT NULL CHECK (state IN
              ('waiting','running','passed','failed','timed_out')),
  pid         INTEGER,
  start_time  INTEGER,
  workspace   TEXT,
  exit_code   INTEGER,
  output_tail TEXT,
  deadline    INTEGER,
  PRIMARY KEY (arrival_id, tip, position, try)
) STRICT;
```

[Catch-up](op-log-watcher.md#finishing-interrupted-work) starts a check as a detached `kk` [process](../appendix-a-glossary.md#ext-process). That process first claims its row, from `waiting` to `running`, with its own `pid` and `start_time`. So two starters cannot run one check twice. It runs the command and writes the exit code and output to `result_file`, under another name first and then renamed. A later catch-up collects the result. If the process is gone with no result file, the check runs again as a new `try`. So does an in-place check whose files changed while it ran. After 3 such tries it counts as one failed attempt.

### `operations`

```sql
CREATE TABLE operations (
  operation_id TEXT PRIMARY KEY,
  repo_id      TEXT NOT NULL REFERENCES repos,
  thread_id    TEXT NOT NULL REFERENCES threads,
  kind         TEXT NOT NULL CHECK (kind IN
               ('create','update','check','arrive','close','cleanup',
               'reopen','restart','repair','trash_restore')),
  state        TEXT NOT NULL
               CHECK (state IN ('running','undoing','stuck','done','undone')),
  actor        TEXT NOT NULL,
  plan         TEXT NOT NULL CHECK (json_valid(plan)),
  deadline     INTEGER,
  error        TEXT,
  ended_at     INTEGER
) STRICT;
CREATE UNIQUE INDEX one_running_operation ON operations(thread_id)
  WHERE state IN ('running','undoing') AND kind <> 'check';
CREATE UNIQUE INDEX one_running_check ON operations(thread_id)
  WHERE state IN ('running','undoing') AND kind = 'check';
CREATE UNIQUE INDEX one_stuck_operation ON operations(thread_id)
  WHERE state = 'stuck';
```

This is the [operations journal](../appendix-a-glossary.md#operations-journal). `plan` holds everything the steps need, so any caller can continue. Waiting for gates is not an operation, and a `check` has its own place. So a [proposed](../appendix-a-glossary.md#proposed) [thread](../appendix-a-glossary.md#thread) can still get updates, except while its [pull request](../appendix-a-glossary.md#ext-pull-request) is open or an in-place check runs.

While an operation is `stuck`, only a `repair` may start on that thread. The [transaction](../appendix-a-glossary.md#ext-transaction) that ends the repair also sets it to `running` or `undoing`, or ends it.

A reopen changes its thread from `closed` to `creating` in the transaction that adds the operation. The [slug](../appendix-a-glossary.md#slug) and folder rules then reserve both. A failed reopen sets it back to `closed`.

### `operation_steps`

```sql
CREATE TABLE operation_steps (
  operation_id TEXT NOT NULL REFERENCES operations,
  position     INTEGER NOT NULL,
  kind         TEXT NOT NULL,
  state        TEXT NOT NULL
               CHECK (state IN ('planned','started','done','undone')),
  tries        INTEGER NOT NULL DEFAULT 0,
  before       TEXT CHECK (json_valid(before)),
  result       TEXT CHECK (json_valid(result)),
  PRIMARY KEY (operation_id, position)
) STRICT;
CREATE UNIQUE INDEX one_started_step ON operation_steps(operation_id)
  WHERE state = 'started';
```

`before` is what was true when the step started, such as the exact [commits](../appendix-a-glossary.md#ext-commit). [Finishing interrupted work](op-log-watcher.md#finishing-interrupted-work) uses it to see whether the effect happened.

### `events`

```sql
CREATE TABLE events (
  seq         INTEGER PRIMARY KEY AUTOINCREMENT,
  at          INTEGER NOT NULL,
  repo_id     TEXT REFERENCES repos,
  thread_id   TEXT REFERENCES threads,
  actor       TEXT NOT NULL,
  kind        TEXT NOT NULL,
  level       TEXT NOT NULL CHECK (level IN ('loud','soft','silent')),
  detail      TEXT NOT NULL CHECK (json_valid(detail)),
  notified_at INTEGER
) STRICT;
CREATE TRIGGER events_keep BEFORE DELETE ON events
  BEGIN SELECT RAISE(ABORT, 'events are kept'); END;
CREATE TRIGGER events_fixed BEFORE UPDATE OF
  seq, at, repo_id, thread_id, actor, kind, level, detail ON events
  BEGIN SELECT RAISE(ABORT, 'events do not change'); END;
```

`seq` is the [cursor](../appendix-a-glossary.md#ext-cursor), or bookmark in the list, for [`kk events --since`](../09-commands.md#kk-events). [SQLite](../appendix-a-glossary.md#ext-sqlite) has one writer at a time, so a reader never sees a lower number appear later. `actor` is `owner`, a [thread](../appendix-a-glossary.md#thread) id, or `kiki` for kiki's own work, with the thread in `thread_id`. Events are [append-only](../appendix-a-glossary.md#ext-append-only) and are not trimmed in v1.

### `trash`

```sql
CREATE TABLE trash (
  entry_id      TEXT PRIMARY KEY,
  repo_id       TEXT NOT NULL REFERENCES repos,
  thread_id     TEXT NOT NULL REFERENCES threads,
  kind          TEXT NOT NULL CHECK (kind IN ('workspace','check','recovery')),
  original_path TEXT NOT NULL,
  trash_path    TEXT NOT NULL UNIQUE,
  saved_commit  TEXT,
  file_record   TEXT CHECK (json_valid(file_record)),
  late_edit     TEXT,
  state         TEXT NOT NULL CHECK (state IN
                ('planned','held','restoring','restored','deleting','deleted')),
  moved_at      INTEGER,
  delete_after  INTEGER,
  CHECK (state <> 'held' OR delete_after IS NOT NULL),
  CHECK (kind <> 'workspace' OR state = 'planned' OR file_record IS NOT NULL)
) STRICT;
```

A row is written before the folder is renamed. `file_record` lists each file that is not ignored, with its [hash](../appendix-a-glossary.md#ext-hash), and the names of ignored paths. Deletion by age first compares the folder with it, leaving out the ignored paths. Any difference is written in `late_edit`. Then the entry is kept, and an [attention event](../appendix-a-glossary.md#attention-event) names it.

Deleting and restoring each claim the row from `held` first, so they cannot run together. A crash while `deleting` continues the deletion. The recovery folder of an update that is `done`, or the copy that lost in a [repair](../03-threads.md#repair), becomes a `recovery` entry and is kept as long as other [trash](../appendix-a-glossary.md#trash). One whose update is still in `recovery` has no entry, so it cannot expire.

### `jj_seen`

```sql
CREATE TABLE jj_seen (
  repo_id  TEXT PRIMARY KEY REFERENCES repos,
  counter  INTEGER NOT NULL,
  op_heads TEXT NOT NULL CHECK (json_valid(op_heads)),
  trunk    TEXT,
  problem  TEXT
) STRICT;
```

`counter` stops a slow reader from [saving old facts](op-log-watcher.md#what-catch-up-does). `problem` says why the repo could not be read, if so.

### `rex_server`

```sql
CREATE TABLE rex_server (
  start_id    TEXT PRIMARY KEY,
  state       TEXT NOT NULL CHECK (state IN ('starting','running','ended')),
  instance_id TEXT UNIQUE,
  pid         INTEGER,
  start_time  INTEGER,
  version     TEXT,
  api         INTEGER,
  ended_at    INTEGER,
  CHECK (state <> 'running' OR (instance_id IS NOT NULL AND pid IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_rex_server ON rex_server((1))
  WHERE state IN ('starting','running');
```

One row per start of the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). See [The dedicated server](terminal-runtime.md#the-dedicated-server).

### `account_limits`

```sql
CREATE TABLE account_limits (
  harness    TEXT NOT NULL,
  account    TEXT NOT NULL,
  seen_at    INTEGER NOT NULL,
  until      INTEGER NOT NULL,
  session_id TEXT REFERENCES sessions,
  PRIMARY KEY (harness, account)
) STRICT;
```

One row is a [limit mark](harness-adapter.md#at-a-usage-limit): this Mac saw the [account](../appendix-a-glossary.md#account) reach its [usage limit](../appendix-a-glossary.md#ext-usage-limit) at `seen_at`. Kiki keeps new work away from it until `until`. A newer limit replaces the row, and a turn that ends well under the account deletes it. The table holds no login and nothing about one.

<a id="hook-trust-table"></a>

### `hook_trust`

Added by migration 3 ([D-0035](https://github.com/skeswa/kiki/blob/main/journal/decisions/0035-trust-codex-hooks-once-per-account.md)).

```sql
CREATE TABLE hook_trust (
  harness         TEXT NOT NULL,
  account         TEXT NOT NULL,
  definition_hash TEXT NOT NULL,
  request_id      TEXT UNIQUE,
  asked_at        INTEGER NOT NULL,
  trusted_at      INTEGER,
  PRIMARY KEY (harness, account, definition_hash)
) STRICT;
```

One row says that you [trusted kiki's hooks](harness-adapter.md#hook-trust) under this [account](../appendix-a-glossary.md#account), for the definition whose [hash](../appendix-a-glossary.md#ext-hash) is `definition_hash`. [`kk account trust`](../09-commands.md#kk-account) writes the row when it starts, with `asked_at` and the `request_id` of that trust run. It fills `trusted_at` when the trusted hook reports in. A launch of a [Codex](../appendix-a-glossary.md#codex) thread needs a row with `trusted_at` for its account and kiki's current hash. A row for an older hash stays, and counts for nothing. Like `account_limits`, it holds nothing about a login.

Migration 3 also adds `claimed_at` to `sessions`: when `kk launch` claimed the attempt and started the harness. A Codex run that is still `claimed` 10 seconds later never reported in, so its thread shows `blocked`.

<a id="repair-findings-table"></a>

### `repair_findings`

Added by migration 3 ([D-0037](https://github.com/skeswa/kiki/blob/main/journal/decisions/0037-show-saved-deep-checks-in-kk-ls.md)).

```sql
CREATE TABLE repair_findings (
  thread_id  TEXT NOT NULL REFERENCES threads,
  problem    TEXT NOT NULL CHECK (problem IN
             ('workspace_unknown','terminal_missing','two_terminals')),
  detail     TEXT NOT NULL,
  found_at   INTEGER NOT NULL,
  checked_at INTEGER NOT NULL,
  PRIMARY KEY (thread_id, problem)
) STRICT;
```

One row is a [repair](../03-threads.md#repair) problem that only [jj](../appendix-a-glossary.md#ext-jj) or [Rex](../appendix-a-glossary.md#rex) can show: jj lost the [workspace](../appendix-a-glossary.md#workspace), the terminal is missing, or there are two terminals. The [watcher](op-log-watcher.md#the-watcher) runs these deep checks when it starts, on its timer, and after a Rex event. It saves each problem it finds. `found_at` is when a check first found it, and `checked_at` is the time of the newest check that still found it. A later check that no longer finds the problem deletes the row. A check that could not run keeps the row and its old time.

[`kk ls`](../09-commands.md#kk-ls) and the [attention list](../appendix-a-glossary.md#attention-list) read only this table and never ask jj or Rex themselves. With no watcher running, nothing new appears. [`kk repair`](../09-commands.md#kk-repair) runs the checks again before it acts.

## Rules the database enforces

These hold even if kiki's own code has a bug:

| Rule                                                                                                                                                                                    | How                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| One open [thread](../appendix-a-glossary.md#thread) per [slug](../appendix-a-glossary.md#slug), folder, and [bookmark](../appendix-a-glossary.md#bookmark) in a repo (folder: anywhere) | `one_open_slug`, `one_open_path`, `one_open_bookmark`             |
| A parent is another thread in the same repo                                                                                                                                             | the paired key on `threads`                                       |
| One waiting and one started [base update](../appendix-a-glossary.md#base-update) per thread                                                                                             | `one_waiting_update`, `one_open_update`                           |
| One live [harness](../appendix-a-glossary.md#harness) run per thread, and one claim per [launch attempt](terminal-runtime.md#launching-an-agent-once)                                   | `one_live_session`, and a claim that only changes a `planned` row |
| A claimed run names its [process](../appendix-a-glossary.md#ext-process), and no process is claimed twice                                                                               | the check and `one_row_per_process`                               |
| One open [wake](../appendix-a-glossary.md#wake) and arrival per thread, and one running operation besides a check                                                                       | `one_open_wake`, `one_open_arrival`, `one_running_operation`      |
| One [note](../appendix-a-glossary.md#note) per reason                                                                                                                                   | `UNIQUE (thread_id, kind, cause)`                                 |
| One started step per operation                                                                                                                                                          | `one_started_step`                                                |
| One [Rex](../appendix-a-glossary.md#rex) server                                                                                                                                         | `one_rex_server`                                                  |
| [Events](../appendix-a-glossary.md#event-list) are never changed or deleted                                                                                                             | the two triggers; a trigger is SQL that runs when a row changes   |

The code enforces the rest, inside a [transaction](../appendix-a-glossary.md#ext-transaction) or under a [lock](op-log-watcher.md#locks):

- parents form a tree: a thread starts under an existing thread, and later moves only to an [ancestor](../appendix-a-glossary.md#ext-ancestor) of its parent or to [trunk](../appendix-a-glossary.md#ext-trunk);
- an open thread's parent is open;
- a move starts only under the thread lock, with no `planned` or `claimed` session if it counts on no harness running;
- a child's [mode](../04-authority.md#modes) and [permission setting](../appendix-a-glossary.md#permission-setting) are never wider than its parent's;
- the [agent cap](../appendix-a-glossary.md#agent-cap), counted in the transaction that adds a `planned` session;
- [cleanup](../appendix-a-glossary.md#cleanup) starts only when no open child is left.

Rows of threads and repos are never deleted. [`kk repo unregister`](../09-commands.md#kk-repo) only fills `unregistered_at`.

## Migrations

A [migration](../appendix-a-glossary.md#ext-migration) is a step that changes the tables for a newer kiki. Migrations are numbered and only go forward.

1. `kk` compares `schema_version` with its own number.
2. If the database is older, `kk` saves a copy as `state.db.before-<number>`, using [SQLite](../appendix-a-glossary.md#ext-sqlite)'s backup.
3. It takes the write [lock](../appendix-a-glossary.md#ext-lock), reads the version again, applies the steps, and saves them in one [transaction](../appendix-a-glossary.md#ext-transaction). A crash leaves the old version whole.
4. If the database is newer, `kk` changes nothing and ends with code 1, naming both versions.

Two commands may start a migration together. The second one waits for the lock and then finds nothing to do.

A migration that has shipped is never edited. A change adds the next one:

| Number | What it does                                                                           |
| ------ | -------------------------------------------------------------------------------------- |
| 1      | Makes `meta`, which holds `schema_version`                                             |
| 2      | Makes the tables of the first build                                                    |
| 3      | Adds [`hook_trust`](#hook-trust-table) and [`repair_findings`](#repair-findings-table) |

Every write transaction reads the version first, so an old [watcher](../appendix-a-glossary.md#watcher) cannot write to new tables. It ends, and the next caller [starts a new one](op-log-watcher.md#starting-and-stopping-the-watcher). A [hook](../appendix-a-glossary.md#ext-hook) never migrates. If the version is not its own, it exits 0 and lets the [agent](../appendix-a-glossary.md#ext-agent) continue.

If SQLite reports damage, kiki stops with code 1 and repairs nothing by itself. The work is safe in [jj](../appendix-a-glossary.md#ext-jj) and in the [workspaces](../appendix-a-glossary.md#workspace), which need no database.
