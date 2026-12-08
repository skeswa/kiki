-- The deep repair checks that `kk watch` runs, saved so that `kk ls` and
-- the attention list can show them without asking jj or Rex.
-- See docs/reference/book/13-architecture/schema.md (repair_findings).
CREATE TABLE repair_findings (
  thread_id  TEXT NOT NULL REFERENCES threads,
  problem    TEXT NOT NULL CHECK (problem IN
             ('workspace_unknown','terminal_missing','two_terminals')),
  detail     TEXT NOT NULL,
  found_at   INTEGER NOT NULL,
  checked_at INTEGER NOT NULL,
  PRIMARY KEY (thread_id, problem)
) STRICT;
