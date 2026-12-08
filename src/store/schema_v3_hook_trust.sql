-- Codex hook trust (D-0035, issue #7). Self-contained, so a merge with
-- another step 3 can renumber it.

-- One row for each account and hook definition that `kk account trust`
-- worked on. `trusted_at` is set when kiki's SessionStart hook reported in
-- from that Codex. `request_id` names the trust run that waits for it.
CREATE TABLE hook_trust (
  harness         TEXT NOT NULL,
  account         TEXT NOT NULL,
  definition_hash TEXT NOT NULL,
  request_id      TEXT UNIQUE,
  asked_at        INTEGER NOT NULL,
  trusted_at      INTEGER,
  PRIMARY KEY (harness, account, definition_hash)
) STRICT;

-- When `kk launch` claimed the attempt and started the harness. A Codex
-- run still `claimed` 10 seconds later never reported in.
ALTER TABLE sessions ADD COLUMN claimed_at INTEGER;
