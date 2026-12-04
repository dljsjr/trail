#!/usr/bin/env sh
# Acceptance test of tasks in each repository kind.
# Usage: TRAIL=/path/to/trail sh repository-kinds.sh
# The binary under test is passed in, so whatever `trail` is on PATH never runs.
set -eu
: "${TRAIL:?set TRAIL to the new trail binary}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() {
  echo "FAIL: $*" >&2
  exit 1
}

export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1
git config --file "$GIT_CONFIG_GLOBAL" user.name "Test User"
git config --file "$GIT_CONFIG_GLOBAL" user.email "test@example.com"
export JJ_USER="Test User" JJ_EMAIL="test@example.com"

# The state that Trail must never change: refs outside refs/trail*, and what Git
# or jj reports about the repository.
snapshot() {
  d=$1 gitdir=$2
  git --git-dir="$gitdir" for-each-ref --format='%(refname) %(objectname)' | grep -v '^refs/trail' || true
  if [ -d "$d/.jj" ]; then
    jj -R "$d" st --no-pager
    jj -R "$d" log --no-pager --no-graph -r 'all()' -T 'commit_id ++ "\n"'
    jj -R "$d" op log --no-pager --no-graph -T 'id ++ "\n"'
  else
    git -C "$d" status --porcelain
  fi
}

# Creates and changes tasks in one repository.
board() {
  d=$1
  t() { "$TRAIL" -C "$d" "$@"; }
  t init
  t project create APP --name "App" --description "Test project" --when-to-read "Tests"
  a=$(t -f json task create -p APP -t "First task" | jq -r .key)
  b=$(t -f json task create -p APP -t "Second task" --priority HIGH | jq -r .key)
  c=$(t -f json task create -p APP -t "A bug" -k BUG | jq -r .key)
  s=$(t -f json task create -p APP -t "A subtask" --parent "$a" | jq -r .key)

  t task pickup "$b"
  t task update "$b" --priority LOW --desc "Body text"
  t -f json task show "$b" |
    jq -e '.status == "IN PROGRESS" and .priority == "LOW" and .body == "Body text" and (.assignee | length > 0)' >/dev/null ||
    fail "show $b in $d"
  t task complete "$c" --resolution WONTFIX
  t -f json task show "$c" | jq -e '.status == "COMPLETE" and .resolution == "WONTFIX"' >/dev/null || fail "complete $c"

  [ "$(t -f json task list -p APP | jq length)" = 4 ] || fail "list -p in $d"
  [ "$(t -f json task list -s 'IN PROGRESS' | jq -r '.[].key')" = "$b" ] || fail "list -s in $d"
  [ "$(t -f json task list --parent "$a" | jq -r '.[].key')" = "$s" ] || fail "list --parent in $d"
  t task list >/dev/null
  t task show "$b" >/dev/null

  [ "$(cat "$d/.trail/tasks/.gitignore")" = "*" ] || fail "ignore file in $d"
  page="$d/.trail/tasks/APP/$b.md"
  grep -q 'IN PROGRESS' "$page" || fail "rendered page $page"

  # A malformed task file is saved aside and restored, and the command fails.
  # The next one succeeds.
  cp "$page" "$work/page.bak"
  printf '%s\n' 'hand edit' >"$page"
  if t task update "$a" --priority HIGH 2>"$work/err"; then
    fail "a malformed task file didn't fail the command"
  fi
  grep -q "$b" "$work/err" || fail "the error does not name the edited file"
  cmp -s "$page" "$work/page.bak" || fail "the task file wasn't restored"
  grep -q 'hand edit' "$d/.trail/tasks/.rejected/$b".*.md || fail "the hand edit wasn't saved"
  t task update "$a" --priority HIGH
}

# Plain Git.
git init -q "$work/plain"
git -C "$work/plain" commit -q --allow-empty -m init
before=$(snapshot "$work/plain" "$work/plain/.git")
board "$work/plain"
[ "$(snapshot "$work/plain" "$work/plain/.git")" = "$before" ] || fail "plain Git changed"

# Colocated jj, with a second workspace as an isolated subagent gets.
jj git init --colocate "$work/coloc" >/dev/null 2>&1
jj -R "$work/coloc" workspace add --name ws2 "$work/coloc-ws2" >/dev/null 2>&1
before=$(snapshot "$work/coloc" "$work/coloc/.git")
board "$work/coloc"
[ "$("$TRAIL" -C "$work/coloc-ws2" -f json task list -p APP | jq length)" = 4 ] || fail "second workspace"
i=0
while [ $i -lt 8 ]; do
  if [ $((i % 2)) = 0 ]; then w="$work/coloc"; else w="$work/coloc-ws2"; fi
  (
    n=0
    while [ $n -lt 10 ]; do
      "$TRAIL" -C "$w" task create -p APP -t "writer $i task $n" >/dev/null
      n=$((n + 1))
    done
  ) &
  i=$((i + 1))
done
wait
[ "$("$TRAIL" -C "$work/coloc" -f json task list -p APP | jq length)" = 84 ] || fail "concurrent writers lost a write"
[ "$(snapshot "$work/coloc" "$work/coloc/.git")" = "$before" ] || fail "colocated jj changed"

# Non-colocated jj.
jj git init --no-colocate "$work/noncoloc" >/dev/null 2>&1
before=$(snapshot "$work/noncoloc" "$work/noncoloc/.jj/repo/store/git")
board "$work/noncoloc"
[ "$(snapshot "$work/noncoloc" "$work/noncoloc/.jj/repo/store/git")" = "$before" ] || fail "non-colocated jj changed"

echo "repository-kinds acceptance: ok"
