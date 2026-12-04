#!/usr/bin/env sh
# Acceptance test of sharing tasks between clones and forks.
# Usage: TRAIL=/path/to/trail sh sharing.sh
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

t() {
  d=$1
  shift
  "$TRAIL" -C "$work/$d" "$@"
}

# The state that Trail must never change: refs outside refs/trail*, and jj's view.
snapshot() {
  d=$1 gitdir=$2
  git --git-dir="$gitdir" for-each-ref --format='%(refname) %(objectname)' | grep -v '^refs/trail' || true
  if [ -d "$work/$d/.jj" ]; then
    jj -R "$work/$d" st --no-pager
    jj -R "$work/$d" log --no-pager --no-graph -r 'all()' -T 'commit_id ++ "\n"'
    jj -R "$work/$d" op log --no-pager --no-graph -T 'id ++ "\n"'
  else
    git -C "$work/$d" status --porcelain
  fi
}

# Tasks as both clones should agree on them.
board() {
  t "$1" -f json task list | jq -S 'sort_by(.id) | map({id, title, status, priority, body})'
}

# Replace the conflict block in a task file with one line.
resolve_in_file() {
  file=$1 line=$2
  awk -v line="$line" '/^<<<<<<< /{skip=1; print line; next} /^>>>>>>> /{skip=0; next} !skip' "$file" >"$file.new"
  mv "$file.new" "$file"
}

git init -q --bare "$work/remote.git"
git clone -q "$work/remote.git" "$work/a" 2>/dev/null
jj git clone --colocate "$work/remote.git" "$work/b" >/dev/null 2>&1
before_a=$(snapshot a "$work/a/.git")
before_b=$(snapshot b "$work/b/.git")

# 1. Clone A sets up Trail and syncs; clone B joins with sync alone.
t a init
t a project create APP --name "App" --description "Test project" --when-to-read "Tests"
x=$(t a -f json task create -p APP -t "First" | jq -r .key)
y=$(t a -f json task create -p APP -t "Second" | jq -r .key)
t a sync --push
t b sync
[ "$(t b -f json task list | jq length)" = 2 ] || fail "B did not join"

# 2. Different changes in both clones converge.
t a task update "$x" --priority HIGH
t b task update "$x" --desc "Body from B"
t b task create -p APP -t "From B" >/dev/null
t a sync --push
t b sync --push
t a sync --push
[ "$(board a)" = "$(board b)" ] || fail "clones differ after concurrent changes"
t a -f json task show "$x" | jq -e '.priority == "HIGH" and .body == "Body from B"' >/dev/null || fail "a change was lost"

# 3. The same field changed in both clones becomes one conflict on both.
t a task update "$y" --priority HIGH
t b task update "$y" --priority LOW
t a sync --push
t b sync --push
t a sync --push
for d in a b; do
  t "$d" -f json task show "$y" | jq -e '.conflicts | length == 1' >/dev/null || fail "no conflict in $d"
done
grep -q '^<<<<<<< ' "$work/b/.trail/tasks/APP/$y.md" || fail "no conflict markers in B's task file"

# 4. Editing the markers away in B resolves the conflict on both clones.
resolve_in_file "$work/b/.trail/tasks/APP/$y.md" "priority: LOW"
t b task list >/dev/null
t b sync --push
t a sync --push
for d in a b; do
  t "$d" -f json task show "$y" | jq -e '(.conflicts | length == 0) and .priority == "LOW"' >/dev/null ||
    fail "conflict not resolved in $d"
done

# 5. A hand edit in A and a command in B on another field both survive.
sed 's/^title: First$/title: First, edited by hand/' "$work/a/.trail/tasks/APP/$x.md" >"$work/page"
mv "$work/page" "$work/a/.trail/tasks/APP/$x.md"
t b task update "$x" --priority LOW
t a sync --push
t b sync --push
t a sync --push
for d in a b; do
  t "$d" -f json task show "$x" | jq -e '.title == "First, edited by hand" and .priority == "LOW"' >/dev/null ||
    fail "a change was lost in $d"
done
t a -f json task history "$x" | jq -e 'any(.[]; .source == "manual_edit")' >/dev/null || fail "history lacks the hand edit"

# 6. A fork's tasks arrive by syncing from the fork by name. A forge's fork, like a
# bare clone, holds no refs/trail/*: the contributor joins from upstream and
# publishes to the fork.
git clone -q --bare "$work/remote.git" "$work/fork.git"
git clone -q "$work/fork.git" "$work/f"
git -C "$work/f" remote add upstream "$work/remote.git"
t f sync upstream
t f task create -p APP -t "From the fork" >/dev/null
t f sync --push
[ "$(snapshot b "$work/b/.git")" = "$before_b" ] || fail "clone B changed outside Trail data"
jj -R "$work/b" git remote add fork "$work/fork.git"
before_b=$(snapshot b "$work/b/.git")
t b sync fork
t b -f json task list | jq -e 'any(.[]; .title == "From the fork")' >/dev/null || fail "the fork's task did not arrive"

# 7. A non-colocated jj clone joins and sees the same tasks.
jj git clone --no-colocate "$work/remote.git" "$work/c" >/dev/null 2>&1
before_c=$(snapshot c "$work/c/.jj/repo/store/git")
t b sync --push
t c sync
[ "$(board b)" = "$(board c)" ] || fail "C differs from B"

[ "$(snapshot a "$work/a/.git")" = "$before_a" ] || fail "clone A changed outside Trail data"
[ "$(snapshot b "$work/b/.git")" = "$before_b" ] || fail "clone B changed outside Trail data"
[ "$(snapshot c "$work/c/.jj/repo/store/git")" = "$before_c" ] || fail "clone C changed outside Trail data"

echo "sharing acceptance: ok"
