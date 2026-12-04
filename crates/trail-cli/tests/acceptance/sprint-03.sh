#!/usr/bin/env sh
# Sprint 3 acceptance test. Usage: TRAIL=/path/to/trail sh sprint-03.sh
# `trail` on PATH is the legacy CLI, so the new binary is passed in.
# Sections carry the number of their point in the sprint's demo. Points 2 and 3
# run last: they need the final store format, and 3 breaks its repository.
set -eu
: "${TRAIL:?set TRAIL to the new trail binary}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() {
  echo "FAIL: $*" >&2
  exit 1
}

export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 XDG_CONFIG_HOME="$work/xdg"
export JJ_CONFIG="$work/jj.toml" JJ_USER="Test User" JJ_EMAIL="test@example.com"
: >"$JJ_CONFIG"
git config --file "$GIT_CONFIG_GLOBAL" user.name "Test User"
git config --file "$GIT_CONFIG_GLOBAL" user.email "test@example.com"

t() {
  d=$1
  shift
  "$TRAIL" -C "$work/$d" "$@"
}

# Sets up Trail with the project APP.
setup() {
  t "$1" init >/dev/null
  t "$1" project create APP --name "App" >/dev/null
}

new_task() {
  t "$1" -f json task create -p APP -t "$2" | jq -r .key
}

task_file() {
  echo "$work/$1/.trail/tasks/APP/$2.md"
}

shown() {
  t "$1" -f json task show "$2"
}

# Changes a file in place with a sed script, which must change something.
edit() {
  sed "$2" "$1" >"$work/sed"
  ! cmp -s "$work/sed" "$1" || fail "'$2' changes nothing in $1"
  cat "$work/sed" >"$1"
}

# Edits a task file so that Trail can't import it, runs a command, and checks
# that the command rejects the edit for a reason that names the field.
reject() {
  d=$1 key=$2 script=$3 field=$4
  shift 4
  file=$(task_file "$d" "$key")
  cp "$file" "$work/original"
  edit "$file" "$script"
  cp "$file" "$work/edited"
  status=0
  t "$d" "$@" >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = 1 ] || fail "a rejected edit didn't fail the command (exit $status)"
  [ ! -s "$work/out" ] || fail "the failed command wrote to stdout"
  grep -qF "APP/$key.md" "$work/err" || fail "the error doesn't name the task file"
  grep -qF "$field" "$work/err" || fail "the error doesn't give the reason"
  set -- "$work/$d/.trail/tasks/.rejected/$key"*.md
  { [ $# = 1 ] && [ -f "$1" ]; } || fail "no single saved copy of the rejected $key"
  cmp -s "$1" "$work/edited" || fail "the saved copy isn't the rejected file"
  grep -qF "$(basename "$1")" "$work/err" || fail "the error doesn't name the saved copy"
  cmp -s "$file" "$work/original" || fail "the rejected file wasn't restored"
}

# 4. An edit Trail can't import is saved aside, the file is restored, and the
# command fails. Edits in other files still import, and a rerun succeeds.
git init -q "$work/r"
setup r
bad=$(new_task r "Rejected")
good=$(new_task r "Accepted")
edit "$(task_file r "$good")" 's/^title: Accepted$/title: Accepted by hand/'
reject r "$bad" 's/^priority: MEDIUM$/priority: URGENT/' priority task list
t r task list >/dev/null || fail "the rerun after a rejected edit failed"
shown r "$good" | jq -e '.title == "Accepted by hand"' >/dev/null || fail "the valid edit in another file was lost"
shown r "$bad" | jq -e '.priority == "MEDIUM"' >/dev/null || fail "the rejected edit was imported"

# 5. A whole-value null is refused. Deleting a field's line unsets the field.
closed=$(new_task r "Closed")
t r task complete "$closed" --resolution DONE >/dev/null
shown r "$closed" | jq -e '.resolution == "DONE"' >/dev/null || fail "the task has no resolution"
reject r "$closed" 's/^status: COMPLETE$/status: NOT STARTED/;s/^resolution: DONE$/resolution: null/' resolution task show "$closed"
# Read as the string "~", this would import.
tilde=$(new_task r "Tilde")
reject r "$tilde" 's/^title: Tilde$/title: ~/' title task show "$tilde"
edit "$(task_file r "$closed")" 's/^status: COMPLETE$/status: NOT STARTED/;/^resolution: DONE$/d'
shown r "$closed" | jq -e '.status == "NOT STARTED" and (has("resolution") | not)' >/dev/null || fail "the deleted line didn't unset the resolution"
t r -f json task history "$closed" | jq -e 'any(.[]; .op == "unset_field" and .source == "manual_edit")' >/dev/null ||
  fail "history lacks the hand edit that unset the resolution"

# 6. A new task is UNASSIGNED, and a task can be unassigned again.
owned=$(new_task r "Owned")
assignee_is() {
  shown r "$owned" | jq -e --arg name "$1" '.assignee.name == $name' >/dev/null || fail "the assignee isn't $1 $2"
}
assignee_is UNASSIGNED "on a new task"
# UNASSIGNED is one reserved identity, not one that each repository creates.
git init -q "$work/u"
setup u
elsewhere=$(new_task u "Elsewhere")
[ "$(shown u "$elsewhere" | jq -r .assignee.id)" = "$(shown r "$owned" | jq -r .assignee.id)" ] ||
  fail "UNASSIGNED differs between repositories"
grep -qx 'assignee: UNASSIGNED' "$(task_file r "$owned")" || fail "the task file doesn't say UNASSIGNED"
t r task pickup "$owned" >/dev/null
assignee_is "Test User" "after pickup"
t r task update "$owned" --unassign >/dev/null
assignee_is UNASSIGNED "after --unassign"
t r task update "$owned" --assignee "Test User" >/dev/null
assignee_is "Test User" "after --assignee with a name"
t r task update "$owned" --assignee UNASSIGNED >/dev/null
assignee_is UNASSIGNED "after --assignee UNASSIGNED"

# 7. Trail's record of the task files can't make it touch a file outside
# .trail/tasks/. The record is changed to name an outside file that holds a task
# file's bytes, as if Trail had written it there.
git init -q "$work/p"
setup p
fox=$(new_task p "Quick fox")
file=$(task_file p "$fox")
for outside in ../../../victim.md "$work/victim.md"; do
  cp "$file" "$work/victim.md"
  cp "$file" "$work/original"
  edit "$(echo "$work"/p/.git/trail/files/*)" "s|APP/$fox.md|$outside|"
  t p task create -p APP -t "Another" >/dev/null || fail "a record that names $outside stopped a write"
  cmp -s "$work/victim.md" "$work/original" || fail "Trail touched $outside"
done

# An edit that keeps the file's size and modification time is never lost. Only
# the bytes show it, so the write that would replace the file saves it aside and
# fails, with its own change saved. The wait and the write let Trail record the
# time as safe to compare.
sleep 4
new_task p "Later" >/dev/null
touch -r "$file" "$work/time"
edit "$file" 's/^title: Quick fox$/title: Quack fox/'
touch -r "$work/time" "$file"
status=0
t p task update "$fox" --priority LOW >/dev/null 2>"$work/err" || status=$?
[ "$status" = 1 ] || fail "replacing an edit with the same size and time didn't fail (exit $status)"
set -- "$work/p/.trail/tasks/.rejected/$fox"*.md
grep -qx 'title: Quack fox' "$1" || fail "an edit with the same size and time was lost"
grep -qx 'Hint: Your change was saved.' "$work/err" || fail "the error doesn't say that the change was saved"
shown p "$fox" | jq -e '.priority == "LOW" and .title == "Quick fox"' >/dev/null || fail "the update wasn't saved"

# 8. `task show` leaves out single values that are absent, and shows relations,
# which are arrays even when empty.
blocked=$(new_task r "Blocked")
blocker=$(new_task r "Blocker")
shown r "$blocked" |
  jq -e '([.. | select(. == null)] == []) and (has("parent") or has("resolution") | not)' >/dev/null ||
  fail "task show prints keys that have no value"
shown r "$blocked" | jq -e '[.conflicts, .blocked_by, .depends_on, .related] == [[], [], [], []]' >/dev/null ||
  fail "task show lacks an empty collection"
file=$(task_file r "$blocked")
awk -v peer="$blocker" '/^---$/ && ++n == 2 { print "blocked_by:"; print "  - " peer } { print }' "$file" >"$work/awk"
cat "$work/awk" >"$file"
shown r "$blocked" | jq -e --arg peer "$blocker" '[.blocked_by, .depends_on, .related] == [[$peer], [], []]' >/dev/null || fail "task show -f json lacks the relation"
t r task show "$blocked" | grep -qF "$blocker" || fail "task show lacks the relation"

# 9. `sync` and `sync <fork>` bring changes in and push nothing; `sync --push`
# publishes.
trail_refs() {
  git --git-dir="$work/$1" for-each-ref --format='%(refname) %(objectname)' refs/trail/
}
git init -q --bare "$work/origin.git"
git clone -q "$work/origin.git" "$work/a" 2>/dev/null
setup a
t a sync >/dev/null
[ -z "$(trail_refs origin.git)" ] || fail "sync pushed"
t a sync --push >/dev/null
[ "$(trail_refs origin.git)" = "$(trail_refs a/.git)" ] || fail "sync --push didn't publish"

# A forge's fork, like a bare clone, holds no Trail data: the contributor joins
# from upstream and publishes to the fork.
git clone -q --bare "$work/origin.git" "$work/fork.git"
jj git clone --colocate "$work/fork.git" "$work/f" >/dev/null 2>&1
jj -R "$work/f" git remote add upstream "$work/origin.git"
published=$(trail_refs origin.git)
t f sync upstream >/dev/null
new_task f "From the fork" >/dev/null
[ -z "$(trail_refs fork.git)" ] || fail "sync upstream pushed to the fork"
t f sync --push >/dev/null
[ "$(trail_refs fork.git)" = "$(trail_refs f/.git)" ] || fail "sync --push didn't publish to the fork"
[ "$(trail_refs origin.git)" = "$published" ] || fail "the contributor changed upstream"

git -C "$work/a" remote add fork "$work/fork.git"
new_task a "Not published" >/dev/null
forked=$(trail_refs fork.git)
t a sync fork >/dev/null
t a -f json task list | jq -e 'any(.[]; .title == "From the fork")' >/dev/null || fail "the fork's task didn't arrive"
[ "$(trail_refs origin.git)" = "$published" ] || fail "sync fork pushed to origin"
[ "$(trail_refs fork.git)" = "$forked" ] || fail "sync fork pushed to the fork"
t a sync --push >/dev/null
[ "$(trail_refs origin.git)" = "$(trail_refs a/.git)" ] || fail "sync --push didn't publish the fork's changes"
[ "$(trail_refs fork.git)" = "$forked" ] || fail "sync --push pushed to the fork"

# 2. The store is one ref, with config.json at the root of its tree.
n() {
  git -C "$work/n" "$@"
}
only_data_ref() {
  [ "$(git --git-dir="$work/$1" for-each-ref --format='%(refname)' refs/trail/)" = refs/trail/data ]
}
git init -q "$work/n"
t n init >/dev/null
only_data_ref n/.git || fail "init didn't create refs/trail/data alone"
[ "$(n ls-tree --name-only refs/trail/data)" = config.json ] || fail "a new store holds more than config.json"
n cat-file blob refs/trail/data:config.json | jq -e 'keys == ["format", "store"] and (.format | type == "number")' >/dev/null ||
  fail "config.json isn't the store's identity"
config=$(n rev-parse refs/trail/data:config.json)
t n project create APP --name "App" >/dev/null
planted=$(new_task n "From the future")
only_data_ref n/.git || fail "a write created another Trail ref"
[ "$(n ls-tree --name-only refs/trail/data | tr '\n' ' ')" = "config.json identity project task " ] ||
  fail "the store's tree isn't config.json and the three type directories"
[ "$(n rev-parse refs/trail/data:config.json)" = "$config" ] || fail "a write changed config.json"
only_data_ref origin.git || fail "the remote holds other Trail refs"

# 3. A change from a newer Trail stops a command that reads it. The script
# stores one as a newer version would: a record with an unknown `op`, appended to
# the task's history.
id=$(shown n "$planted" | jq -r .id)
path=$(n ls-tree -r --name-only refs/trail/data | grep "/$id/")
n cat-file blob "refs/trail/data:$path" >"$work/records"
create=$(head -n 1 "$work/records")
printf '%s\n' "$create" |
  jq -cS --arg id "$id" '. + {entity: $id, lamport: 2, op: "teleport", payload: {}}' >"$work/unknown"
cat "$work/unknown" >>"$work/records"
blob=$(n hash-object -w "$work/records")
old=$(n rev-parse refs/trail/data)
(
  export GIT_INDEX_FILE="$work/index"
  n read-tree "$old"
  n update-index --cacheinfo "100644,$blob,$path"
  tree=$(n write-tree)
  n update-ref refs/trail/data "$(n commit-tree "$tree" -p "$old" -m "A change from a newer Trail")" "$old"
)
status=0
t n task show "$planted" >"$work/out" 2>"$work/err" || status=$?
[ "$status" = 1 ] || fail "task show read a change from a newer Trail (exit $status)"
[ ! -s "$work/out" ] || fail "the failed command wrote to stdout"
grep -qx 'Hint: Update Trail.' "$work/err" || fail "the error doesn't say to update Trail"
! grep -q 'Trail data is damaged' "$work/err" || fail "newer data reads as damaged"

echo "sprint 3 acceptance: ok"
