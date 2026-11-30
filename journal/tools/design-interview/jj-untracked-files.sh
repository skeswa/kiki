#!/bin/sh
# What happens to files jj does not track when kiki moves a workspace onto a
# new base. Ignored files and new files above jj's size limit are not saved in
# any revision. Makes throwaway repositories, makes no network calls, and
# deletes nothing. Run it as: sh jj-untracked-files.sh
#
# The size limit: https://docs.jj-vcs.dev/latest/config/#maximum-size-for-new-files
set -u
export JJ_USER=probe JJ_EMAIL=probe@example.com
root=$(mktemp -d "${TMPDIR:-/tmp}/kiki-jj-untracked.XXXXXX") || exit 1
q() { jj "$@" >/dev/null 2>&1; }
id() { jj log --ignore-working-copy --no-graph -r "$1" -T commit_id; }
jj --version
cd "$root" && q git init p && cd p || exit 1
echo "size limit: $(jj config get snapshot.max-new-file-size)"
echo 1 >a; echo .env >.gitignore; q commit -m T0; q workspace add -r @- ../A
cd ../A || exit 1; echo x >f; q commit -m a1; a1=$(id @-); q workspace add -r "$a1" ../B
cd ../B || exit 1; echo b >b; q commit -m b1; b1=$(id @-)
dd if=/dev/zero of=big.bin bs=1048576 count=3 2>/dev/null; echo secret >.env
big=$(cksum <big.bin)
jj st >/dev/null 2>err; echo "jj st with a 3 MiB new file: exit $?, $(grep -c Refused err) refusal warning"
echo "big.bin tracked: $(jj file list 2>/dev/null | grep -c big.bin)"
cd ../A || exit 1; echo 2 >f2; q commit -m a2; a2=$(id @-)
cd ../B || exit 1; q rebase -s "$b1" -d "$a2"
echo "after a move: .env=$(cat .env), big.bin same bytes: $([ "$(cksum <big.bin)" = "$big" ] && echo yes || echo NO)"
cd ../A || exit 1; echo fromparent >.env; echo p >big.bin; q file track --include-ignored .env; q commit -m a3; a3=$(id @-)
cd ../B || exit 1; b1=$(id 'description(exact:"b1\n")')
jj rebase -s "$b1" -d "$a3" 2>&1 | grep skipped
echo "after a move whose base adds both names: .env=$(cat .env), big.bin same bytes: $([ "$(cksum <big.bin)" = "$big" ] && echo yes || echo NO)"
jj st 2>/dev/null | grep -E '\.env|big\.bin'
echo "folders left in: $root"
