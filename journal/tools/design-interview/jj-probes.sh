#!/bin/sh
# Repeats the jj probes behind the 2026-11-30 design interview. It makes
# throwaway repositories in a new folder, makes no network calls, and deletes
# nothing. Run it as: sh jj-probes.sh
#
# jj is the version-control tool kiki drives: https://docs.jj-vcs.dev/latest/
# "Stale" means a workspace's files are behind its recorded commit:
# https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy
set -u
export JJ_USER=probe JJ_EMAIL=probe@example.com
root=$(mktemp -d "${TMPDIR:-/tmp}/kiki-jj-probes.XXXXXX") || exit 1
q() { jj "$@" >/dev/null 2>&1; }
id() { jj log --ignore-working-copy --no-graph -r "$1" -T commit_id; }
stale() { if jj st >/dev/null 2>&1; then echo no; else echo YES; fi; }
jj --version

echo "== 1. A child on the parent's @ goes stale when the parent's files are saved"
cd "$root" && q git init p1 && cd p1 || exit 1
echo 1 >a; q describe -m A; q workspace add -r @ ../c1; echo 2 >>a; q st
cd ../c1 || exit 1; echo "child stale: $(stale)"
echo unsaved >dirty; jj workspace update-stale >/dev/null 2>&1
echo "update-stale exit: $?; unsaved file still on disk: $([ -e dirty ] && echo yes || echo NO)"

echo "== 2. A child on the parent's finished revision does not"
cd "$root" && q git init p2 && cd p2 || exit 1
echo 1 >a; q commit -m A; q workspace add -r @- ../c2; echo 2 >>a; q st
cd ../c2 || exit 1; echo "child stale: $(stale)"

echo "== 3. In a chain A, B, C, moving B makes C stale"
cd "$root" && q git init p3 && cd p3 || exit 1
echo 1 >a; q commit -m T0; q workspace add -r @- ../A3
cd ../A3 || exit 1; echo A >A1; q commit -m a1; a1=$(id @-); q workspace add -r "$a1" ../B3
cd ../B3 || exit 1; echo B >B1; q commit -m b1; b1=$(id @-); q workspace add -r "$b1" ../C3
cd ../C3 || exit 1; echo C >C1; q commit -m c1
cd ../A3 || exit 1; echo 2 >A2; q commit -m a2; a2=$(id @-)
cd ../C3 || exit 1; echo "C stale after A finishes a revision: $(stale)"
echo unsaved >dirty; echo more >>C1; mkdir "$root/saved"; cp dirty C1 "$root/saved/"
cd ../B3 || exit 1; q rebase -s "$b1" -d "$a2"
cd ../C3 || exit 1; echo "C stale after B moves: $(stale)"

echo "== 4. Getting C's unsaved edits back"
jj workspace update-stale >/dev/null 2>&1
echo "on disk after update-stale: $([ -e dirty ] && echo yes || echo NO)"
change=$(jj log --ignore-working-copy --no-graph -r @ -T change_id); clean=$(id @)
edits=$(id "change_id($change) & ~empty()"); q edit "$edits"; q abandon "$clean"
cmp -s dirty "$root/saved/dirty" && cmp -s C1 "$root/saved/C1" && echo "edited files restored byte for byte" || echo "NOT RESTORED"

echo "== 5. Telling whether a thread's work is in a squash commit"
cd "$root" && q git init p5 && cd p5 || exit 1
seq 1 20 >f; echo base >g; q commit -m T0; t0=$(id @-)
sed 's/^5$/five/' f >t && mv t f; q commit -m r1; r1=$(id @-)
sed 's/^five$/FIVE/' f >t && mv t f; echo n >new; q commit -m r2; r2=$(id @-)
echo child >b; q commit -m b1; b1=$(id @-)
q new "$t0"; echo other >o; q commit -m other; other=$(id @-)
q new "$other"; sed 's/^5$/FIVE/' f >t && mv t f; echo n >new; q commit -m squash; sq=$(id @-)
sed 's/^FIVE$/FIVE!/' f >t && mv t f; q commit -m later; later=$(id @-)
q new "$other"; sed 's/^5$/FIVE/' f >t && mv t f; echo n >new; echo fix >>g; q commit -m extra; extra=$(id @-)
q new "$other"; sed 's/^5$/FIVER/' f >t && mv t f; echo n >new; q commit -m changed; changed=$(id @-)
landed() { # trunk commit, thread tip, label
  q new --no-edit "$1" "$2"
  m=$(jj log --no-graph -r "children($1) & children($2)" -T commit_id)
  files=$(jj diff --from "$1" --to "$m" --summary 2>/dev/null | wc -l | tr -d ' ')
  state=$(jj log --no-graph -r "$m" -T 'if(conflict,"conflict","clean")')
  q abandon "$m"
  echo "$3: $files files differ, $state"
}
landed "$sq" "$r2" "its own squash"
landed "$other" "$r2" "an unrelated trunk commit"
landed "$later" "$r2" "a later trunk commit that edits the same line"
landed "$extra" "$r2" "a squash with a reviewer's edit in another file"
landed "$changed" "$r2" "a squash where the reviewer changed the same line"
landed "$sq" "$b1" "the parent's squash, checked for the child"
q duplicate "$r1" "$r2" -d "$sq"
echo "rebasing each revision instead:"
jj log --no-graph -r "descendants($sq) & description(glob:'r*')" -T '"  " ++ description.first_line() ++ if(empty," empty","") ++ if(conflict," conflict","") ++ "\n"'
q rebase -s "$b1" -d "$later"
jj log --no-graph -r "description(glob:'b1*')" -T '"moving only the child: " ++ if(conflict,"conflict","clean") ++ "\n"'
echo "folders left in: $root"
