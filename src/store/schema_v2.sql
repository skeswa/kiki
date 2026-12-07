-- Migration 2: every table in docs/reference/book/13-architecture/schema.md.
--
-- The book's SQL leaves out columns that only record when a row was made.
-- They are here as `created_at`, in whole milliseconds since 1970 (UTC), on
-- each table whose rows stand for something that is made once.
--
-- SQLite checks a foreign key only when a row changes, so a table may name
-- one that is made further down, as `sessions` names `wakes`.

CREATE TABLE repos (
  repo_id         TEXT PRIMARY KEY,
  root_path       TEXT NOT NULL,
  op_heads_path   TEXT NOT NULL,
  unregistered_at INTEGER,
  created_at      INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX one_repo_per_path
  ON repos(op_heads_path) WHERE unregistered_at IS NULL;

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
  created_at      INTEGER NOT NULL,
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
  created_at         INTEGER NOT NULL,
  UNIQUE (thread_id, attempt),
  CHECK (state NOT IN ('claimed','running')
         OR (pid IS NOT NULL AND start_time IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_live_session ON sessions(thread_id)
  WHERE state IN ('planned','claimed','running');
CREATE UNIQUE INDEX one_row_per_process ON sessions(pid, start_time)
  WHERE state IN ('claimed','running');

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
  ended_at      INTEGER,
  created_at    INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX one_waiting_update ON base_updates(thread_id)
  WHERE state = 'waiting';
CREATE UNIQUE INDEX one_open_update ON base_updates(thread_id)
  WHERE state IN ('updating','recovery');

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
  created_at    INTEGER NOT NULL,
  UNIQUE (thread_id, kind, cause)
) STRICT;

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
  ended_at   INTEGER,
  created_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX one_open_wake ON wakes(thread_id)
  WHERE state IN ('waiting','sent');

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
  ended_at      INTEGER,
  created_at    INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX one_open_arrival ON arrivals(thread_id)
  WHERE state IN
  ('wanted','checking','waiting_approval','ready','moving');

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
  ended_at     INTEGER,
  created_at   INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX one_running_operation ON operations(thread_id)
  WHERE state IN ('running','undoing') AND kind <> 'check';
CREATE UNIQUE INDEX one_running_check ON operations(thread_id)
  WHERE state IN ('running','undoing') AND kind = 'check';
CREATE UNIQUE INDEX one_stuck_operation ON operations(thread_id)
  WHERE state = 'stuck';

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
  created_at    INTEGER NOT NULL,
  CHECK (state <> 'held' OR delete_after IS NOT NULL),
  CHECK (kind <> 'workspace' OR state = 'planned' OR file_record IS NOT NULL)
) STRICT;

CREATE TABLE jj_seen (
  repo_id  TEXT PRIMARY KEY REFERENCES repos,
  counter  INTEGER NOT NULL,
  op_heads TEXT NOT NULL CHECK (json_valid(op_heads)),
  trunk    TEXT,
  problem  TEXT
) STRICT;

CREATE TABLE rex_server (
  start_id    TEXT PRIMARY KEY,
  state       TEXT NOT NULL CHECK (state IN ('starting','running','ended')),
  instance_id TEXT UNIQUE,
  pid         INTEGER,
  start_time  INTEGER,
  version     TEXT,
  api         INTEGER,
  ended_at    INTEGER,
  created_at  INTEGER NOT NULL,
  CHECK (state <> 'running' OR (instance_id IS NOT NULL AND pid IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_rex_server ON rex_server((1))
  WHERE state IN ('starting','running');

CREATE TABLE account_limits (
  harness    TEXT NOT NULL,
  account    TEXT NOT NULL,
  seen_at    INTEGER NOT NULL,
  until      INTEGER NOT NULL,
  session_id TEXT REFERENCES sessions,
  PRIMARY KEY (harness, account)
) STRICT;
