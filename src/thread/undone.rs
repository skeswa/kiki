//! Finding work that undoes the thread's last base update, for `kk done`
//! (D-0032, `journal/decisions/0032-catch-edits-that-undo-a-base-update.md`).
//!
//! A base update brings the parent's new lines into a child thread. An
//! agent can then lose them by accident. Two ways were seen:
//!
//! - An editor that still held the old file saves it again.
//! - A shell command rewrites the whole file from the agent's memory of
//!   it. The agent's own edit is in the new file, but the base's new
//!   line is not (observation 4 in
//!   `docs/reference/book/15-build-sequencing.md#observations`).
//!
//! Kiki compares the files line by line. For each file the update
//! changed, it looks at each place (a "hunk") where the update changed
//! lines. A hunk was undone when all three hold:
//!
//! 1. a line that the update added is gone from the thread's head,
//! 2. the agent's own work did not change that place, and
//! 3. the lines that the update removed are back.
//!
//! Example: the update turned `one` into `two`. A head that says `one`
//! again undid it. A head that says `three` did not, since the agent
//! changed that place on purpose.
//!
//! The first `kk done` refuses once and leaves a note. A second one goes
//! ahead and records a soft `base_change_undone` event, which the attention list
//! shows (`docs/reference/book/05-cascade.md#edits-that-undo-an-update`).

use rusqlite::OptionalExtension;
use serde_json::json;

use super::view;
use crate::catchup::Repo;
use crate::chain::{self, Chain};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::jj;
use crate::store::{Event, Store, record_event};

/// Files whose base change the agent undid on purpose: it ran `kk done`
/// again after kiki's note. `kk done` records them once it has committed.
#[derive(Debug)]
pub(crate) struct OnPurpose {
    update_id: String,
    files: Vec<String>,
}

/// Refuses `kk done` once when the head undoes the last base update. On a
/// later run it returns the files, so that `kk done` can record them.
pub(crate) fn refuse_once(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    row: &view::Row,
    chain: &Chain,
) -> Result<Option<OnPurpose>, Failure> {
    let Some((head, _)) = &chain.head else {
        return Ok(None);
    };
    let last: Option<(String, String, String, Option<String>)> = store
        .reader()
        .query_row(
            "SELECT update_id, from_commit, to_commit, changed_paths FROM base_updates
             WHERE thread_id = ?1 AND state = 'done'
             ORDER BY ended_at DESC, created_at DESC LIMIT 1",
            [&row.thread_id],
            |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?, found.get(3)?)),
        )
        .optional()
        .map_err(db("read the last update"))?;
    let Some((update_id, from, to, changed)) = last else {
        return Ok(None);
    };
    let Some(op) = jj::list_op_heads(&repo.op_heads_path)
        .ok()
        .and_then(|heads| heads.into_iter().next())
    else {
        return Ok(None);
    };
    let undone: Vec<String> = changed_paths(changed.as_deref())
        .into_iter()
        .filter(|path| {
            let at = |commit: &str| file_bytes(cx, repo, &op, commit, path);
            undoes(&at(&from), &at(&to), &at(head))
        })
        .collect();
    if undone.is_empty() {
        return Ok(None);
    }

    let cause = format!("undo:{update_id}");
    let warned: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM notes
               WHERE thread_id = ?1 AND kind = 'update' AND cause = ?2)",
            [&row.thread_id, &cause],
            |found| found.get(0),
        )
        .map_err(db("read the thread's notes"))?;
    if warned {
        return Ok(Some(OnPurpose {
            update_id,
            files: undone,
        }));
    }
    let text = format!(
        "{} undoes part of the last base update, in {}: lines that the update \
         added are gone, and the lines it replaced are back. If you meant that, \
         run kk done again. If not, read the files from {} and redo your edit.",
        row.slug,
        undone.join(", "),
        chain::short(&to)
    );
    let now = cx.now();
    store.write(|tx| {
        crate::note::store(tx, &row.thread_id, "update", &cause, &text, now)?;
        Ok(())
    })?;
    Err(Failure::new(4, "undoes_update", text))
}

/// Records the soft `base_change_undone` event, once for each update. The
/// attention list shows it while the thread is open
/// ([`crate::cli::attention`]).
pub(crate) fn record(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    on_purpose: &OnPurpose,
    commit: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    let actor = super::create::caller_name();
    store.write(|tx| {
        let seen: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'base_change_undone'
                   AND thread_id = ?1 AND json_extract(detail, '$.update_id') = ?2)",
                [&row.thread_id, &on_purpose.update_id],
                |found| found.get(0),
            )
            .map_err(db("read the thread's events"))?;
        if !seen {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&row.repo_id),
                    thread_id: Some(&row.thread_id),
                    actor: &actor,
                    kind: "base_change_undone",
                    level: "soft",
                    detail: json!({
                        "update_id": on_purpose.update_id,
                        "files": on_purpose.files,
                        "commit": commit,
                    }),
                },
            )?;
        }
        Ok(())
    })
}

/// The paths in `base_updates.changed_paths`: a JSON list of paths, or
/// of objects with a `path`.
fn changed_paths(text: Option<&str>) -> Vec<String> {
    let Some(list) = text.and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
    else {
        return Vec::new();
    };
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().or_else(|| item["path"].as_str()))
        .map(str::to_string)
        .collect()
}

/// A file's bytes in one commit, or `None` if it is not there.
fn file_bytes(
    cx: &Context<'_>,
    repo: &Repo,
    op: &str,
    commit: &str,
    path: &str,
) -> Option<Vec<u8>> {
    let fileset = format!(
        "root-file:\"{}\"",
        path.replace('\\', "\\\\").replace('"', "\\\"")
    );
    cx.outside
        .jj
        .read_at(
            &repo.root_path,
            op,
            &["file", "show", "-r", commit, &fileset],
        )
        .ok()
        .map(|output| output.stdout)
}

/// Whether `head` undoes the change from `from` to `to` in one file. A
/// missing file counts as an empty one.
fn undoes(from: &Option<Vec<u8>>, to: &Option<Vec<u8>>, head: &Option<Vec<u8>>) -> bool {
    let lines = |bytes: &Option<Vec<u8>>| -> Vec<Vec<u8>> {
        bytes
            .as_deref()
            .unwrap_or_default()
            .split_inclusive(|byte| *byte == b'\n')
            .map(<[u8]>::to_vec)
            .collect()
    };
    let (from, to, head) = (lines(from), lines(to), lines(head));
    undone_hunk(&from, &to, &head)
}

/// Whether some hunk of the change from `from` to `to` is undone in
/// `head`, by the three rules in this module's comment. A file whose
/// changes are too big to compare counts as not undone.
fn undone_hunk<T: PartialEq>(from: &[T], to: &[T], head: &[T]) -> bool {
    let (Some(base), Some(agent), Some(after)) = (
        Diff::new(from, to),
        Diff::new(from, head),
        Diff::new(to, head),
    ) else {
        return false;
    };
    base.hunks().into_iter().any(|hunk| {
        // Rule 1: a line the update added is gone from the head.
        let lost = hunk.new.clone().any(|line| !after.kept_old[line]);
        // Rules 2 and 3: the old lines of this place are all in the head,
        // and the agent put no line in among them. For a hunk that only
        // added lines, the place is the gap where they went.
        let gaps = if hunk.old.is_empty() {
            hunk.old.start..hunk.old.start + 1
        } else {
            hunk.old.start + 1..hunk.old.end
        };
        let untouched = hunk.old.clone().all(|line| agent.kept_old[line])
            && gaps.into_iter().all(|gap| !agent.inserted_at[gap]);
        lost && untouched
    })
}

/// One place where a change replaced the lines `old` of the old file with
/// the lines `new` of the new file. Either range may be empty.
#[derive(Debug, PartialEq)]
struct Hunk {
    old: std::ops::Range<usize>,
    new: std::ops::Range<usize>,
}

/// A line diff of two files: which lines stayed the same.
///
/// A line diff matches up the lines that two files share, in order, and
/// calls the rest removed or added. The matched lines are a longest
/// common subsequence (LCS) of the two files.
///
/// LCS: <https://en.wikipedia.org/wiki/Longest_common_subsequence>
struct Diff {
    /// Matched pairs `(old line, new line)`, in order.
    pairs: Vec<(usize, usize)>,
    /// For each old line, whether the new file kept it.
    kept_old: Vec<bool>,
    /// For each gap in the old file, whether the new file added lines
    /// there. Gap `g` is just before old line `g`, so there is one more gap
    /// than lines. When lines are both removed and added in one place,
    /// every gap of that place counts.
    inserted_at: Vec<bool>,
    old_len: usize,
    new_len: usize,
}

impl Diff {
    /// The most edits that [`Diff::new`] tries before it gives up, after
    /// the lines that both files share at the start and end are set
    /// aside. Myers' method keeps about `edits²` numbers, so this bounds
    /// its memory to a few megabytes.
    const MAX_EDITS: usize = 2000;

    /// Compares `old` with `new`, or returns `None` when they differ by
    /// more than [`Diff::MAX_EDITS`] lines.
    fn new<T: PartialEq>(old: &[T], new: &[T]) -> Option<Diff> {
        let pairs = matches(old, new)?;
        let mut kept_old = vec![false; old.len()];
        let mut inserted_at = vec![false; old.len() + 1];
        // A matched pair one past the ends makes the loop see the last place.
        let mut last = (0, 0);
        for &(o, n) in pairs.iter().chain([(old.len(), new.len())].iter()) {
            if n > last.1 {
                inserted_at[last.0..=o].fill(true);
            }
            if o < old.len() {
                kept_old[o] = true;
            }
            last = (o + 1, n + 1);
        }
        Some(Diff {
            pairs,
            kept_old,
            inserted_at,
            old_len: old.len(),
            new_len: new.len(),
        })
    }

    /// The places where the two files differ, in order.
    fn hunks(&self) -> Vec<Hunk> {
        let mut hunks = Vec::new();
        let mut last = (0, 0);
        for &(o, n) in self
            .pairs
            .iter()
            .chain([(self.old_len, self.new_len)].iter())
        {
            if o > last.0 || n > last.1 {
                hunks.push(Hunk {
                    old: last.0..o,
                    new: last.1..n,
                });
            }
            last = (o + 1, n + 1);
        }
        hunks
    }
}

/// The matched line pairs of a shortest edit between `a` and `b`, found
/// with Myers' diff method. `None` when it needs more than
/// [`Diff::MAX_EDITS`] edits.
///
/// Myers' method walks a grid, one row per line of `b` and one column
/// per line of `a`. A step right removes a line of `a`, a step down adds a
/// line of `b`, and a diagonal step matches equal lines for free. It
/// tries 0 edits, then 1, then 2, and so on, and keeps for each diagonal
/// `k = x - y` how far right it got. Like a flood fill, the first round
/// that reaches the far corner used the fewest edits. Then it walks back
/// through the saved rounds to find which lines matched.
///
/// Myers' diff: <http://www.xmailserver.org/diff2.pdf>
fn matches<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize)>> {
    // Lines that both files share at the start and the end match for sure.
    // Setting them aside keeps the search small for a typical edit.
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mid_a, mid_b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut pairs: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    for (i, j) in myers(mid_a, mid_b)? {
        pairs.push((start + i, start + j));
    }
    let (tail_a, tail_b) = (a.len() - end, b.len() - end);
    pairs.extend((0..end).map(|i| (tail_a + i, tail_b + i)));
    Some(pairs)
}

/// The core of [`matches`], for the lines between the shared start and
/// end.
fn myers<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = (a.len() + b.len()).min(Diff::MAX_EDITS) as isize;
    // `far[k + offset]` is how far right diagonal `k` got so far.
    let offset = limit + 1;
    let mut far = vec![0isize; (2 * offset + 1) as usize];
    // `rounds[d]` keeps diagonals `-d - 1 ..= d + 1` of `far`, as they were
    // before round `d`, for the walk back.
    let mut rounds: Vec<Vec<isize>> = Vec::new();
    let at = |k: isize| (k + offset) as usize;
    for d in 0..=limit {
        rounds.push(far[at(-d - 1)..=at(d + 1)].to_vec());
        for k in (-d..=d).step_by(2) {
            // Come down from diagonal k + 1, or right from k - 1, whichever
            // got further.
            let mut x = if k == -d || (k != d && far[at(k - 1)] < far[at(k + 1)]) {
                far[at(k + 1)]
            } else {
                far[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            far[at(k)] = x;
            if x >= n && y >= m {
                return Some(walk_back(&rounds, n, m));
            }
        }
    }
    None
}

/// Follows the saved rounds of [`myers`] back from the far corner and
/// collects the diagonal steps, which are the matched lines.
fn walk_back(rounds: &[Vec<isize>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let (mut x, mut y) = (n, m);
    let mut pairs = Vec::new();
    for d in (0..rounds.len() as isize).rev() {
        let far = |k: isize| rounds[d as usize][(k + d + 1) as usize];
        let k = x - y;
        let previous = if k == -d || (k != d && far(k - 1) < far(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let previous_x = far(previous);
        let previous_y = previous_x - previous;
        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        x = previous_x;
        y = previous_y;
    }
    pairs.reverse();
    pairs
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}

/// The line diff is a search with an index-heavy walk back, which is easy
/// to get subtly wrong, and the end-to-end tests in `tests/done.rs` reach
/// only a few shapes of it. These check it on many small cases against
/// the slow, obvious answer.
#[cfg(test)]
mod tests {
    use super::*;

    /// The length of a longest common subsequence, by the textbook table.
    fn lcs_len(a: &[u8], b: &[u8]) -> usize {
        let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i][j] = if a[i] == b[j] {
                    table[i + 1][j + 1] + 1
                } else {
                    table[i + 1][j].max(table[i][j + 1])
                };
            }
        }
        table[0][0]
    }

    #[test]
    fn matches_are_a_longest_common_subsequence() {
        // Every pair of short strings over a two-letter alphabet.
        let words: Vec<Vec<u8>> = (0..6)
            .flat_map(|len| {
                (0..1u32 << len).map(move |bits| {
                    (0..len)
                        .map(|i| if bits >> i & 1 == 1 { b'x' } else { b'y' })
                        .collect()
                })
            })
            .collect();
        for a in &words {
            for b in &words {
                let pairs = matches(a, b).unwrap();
                assert_eq!(pairs.len(), lcs_len(a, b), "{a:?} {b:?}");
                for window in pairs.windows(2) {
                    assert!(window[0].0 < window[1].0 && window[0].1 < window[1].1);
                }
                for &(i, j) in &pairs {
                    assert_eq!(a[i], b[j]);
                }
            }
        }
    }

    #[test]
    fn hunks_and_gaps_follow_the_matches() {
        let diff = Diff::new(b"abcd", b"aXcdY").unwrap();
        assert_eq!(
            diff.hunks(),
            [
                Hunk {
                    old: 1..2,
                    new: 1..2
                },
                Hunk {
                    old: 4..4,
                    new: 4..5
                },
            ]
        );
        assert_eq!(diff.kept_old, [true, false, true, true]);
        assert_eq!(diff.inserted_at, [false, true, true, false, true]);
    }

    #[test]
    fn the_three_rules() {
        // from "abc"; the update adds N after a.
        let (from, to) = (b"abc".as_slice(), b"aNbc".as_slice());
        // A stale copy.
        assert!(undone_hunk(from, to, b"abc"));
        // A rewrite that keeps the agent's own edit far away but drops N.
        assert!(undone_hunk(from, to, b"abcZ"));
        // The agent changed N on purpose.
        assert!(!undone_hunk(from, to, b"aMbc"));
        // N is still there.
        assert!(!undone_hunk(from, to, b"aNbcZ"));
        // A replaced line that the agent changed again is not an undo.
        assert!(!undone_hunk(b"o".as_slice(), b"t", b"h"));
        assert!(undone_hunk(b"o".as_slice(), b"t", b"o"));
    }
}
