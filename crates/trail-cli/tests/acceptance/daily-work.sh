#!/usr/bin/env sh
# Usage: sh crates/trail-cli/tests/acceptance/daily-work.sh /absolute/path/to/trail [section]
# Sections: search, regex, owner, relations, blocker-guard, subtask-guard.
set -eu

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

if [ "$#" -eq 0 ] && [ -n "${TRAIL:-}" ]; then
  set -- "$TRAIL"
fi
[ "$#" -ge 1 ] && [ "$#" -le 2 ] || fail "Pass the absolute path to trail and, optionally, one section"
trail=$1
case "$trail" in
  /*) [ -x "$trail" ] || fail "Not executable: $trail" ;;
  *) fail "Use an absolute path to trail: $trail" ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
repo=$work/repo
unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 XDG_CONFIG_HOME="$work/xdg"
owner="Demo User"
git init -q "$repo"
git -C "$repo" config user.name "$owner"
git -C "$repo" config user.email demo@example.com

t() {
  "$trail" -C "$repo" "$@"
}

new_task() {
  task=$(t -f json task create -p APP "$@")
  printf '%s\n' "$task" | jq -er '.id'
}

current_key() {
  task=$(t -f json task show "$1")
  printf '%s\n' "$task" | jq -er '.key'
}

show_parent() {
  t -f json task show "$parent"
}

find_parent() {
  found=$(t -f json task list -p APP "$@")
  printf '%s\n' "$found" | jq -e --arg parent "$parent" 'map(.key) == [$parent]' >/dev/null ||
    fail "Expected search to return only $parent: $*"
}

show_owner() {
  state=$(show_parent)
  printf '%s\n' "$state" | jq -e --arg owner "$owner" '
    .assignee.name == $owner and .assignee.id == .reporter.id and
    (.assignee.id | test("^[0123456789abcdefghjkmnpqrstvwxyz]{52}$"))
  ' >/dev/null || fail "Expected the assignee's full ID in JSON"
  text=$(t task show "$parent")
  printf '%s\n' "$text" | grep -Eq "^Assignee:[[:space:]]+$owner\$" || {
    printf '%s\n' "$text" | grep '^Assignee:' >&2 || true
    fail "Expected only $owner on the text assignee line"
  }
}

show_blocker() {
  shown=$(show_parent)
  printf '%s\n' "$shown" | jq -e --arg blocker "$blocker" '.blocked_by == [$blocker]' >/dev/null ||
    fail "Expected $blocker as the only blocker of $parent"
}

set_blocker() {
  t task update "$parent" --blocked-by "$blocker" >/dev/null
  show_blocker
  text=$(t task show "$parent")
  printf '%s\n' "$text" | grep -qxF "Blocked by: $blocker" || fail "Expected the blocker key $blocker in text"
}

clear_blocker() {
  t task update "$parent" --blocked-by '' >/dev/null
  shown=$(show_parent)
  printf '%s\n' "$shown" | jq -e '.blocked_by == []' >/dev/null || fail "Expected no blockers for $parent"
}

refuse_unchanged() {
  action=$1 peer=$2 reason=$3
  shift 3
  before=$(show_parent)
  tip=$(git -C "$repo" rev-parse refs/trail/data)
  status=0
  t "$@" >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = 1 ] || {
    if [ "$status" != 0 ]; then
      cat "$work/err" >&2
    fi
    fail "Expected Trail to refuse $action because of $peer ($reason), got exit $status"
  }
  [ ! -s "$work/out" ] || fail "A refused command wrote to stdout"
  if ! grep -q '^Error: ' "$work/err" || ! grep -qiE "$reason" "$work/err" || ! grep -qF "$peer" "$work/err"; then
    cat "$work/err" >&2
    fail "Expected the error to name $peer as the reason to refuse $action"
  fi
  [ "$(git -C "$repo" rev-parse refs/trail/data)" = "$tip" ] || fail "Refusing $action changed Trail data"
  after=$(show_parent)
  [ "$after" = "$before" ] || fail "Refusing $action changed $parent"
}

review() {
  t task update "$1" --status 'NEEDS REVIEW' >/dev/null
}

refuse_blocked_review() {
  refuse_unchanged "review of $parent" "$blocker" 'blocked|blocker' task update "$parent" --status 'NEEDS REVIEW'
}

refuse_open_subtask() {
  refuse_unchanged "completion of $parent" "$subtask" subtask task complete "$parent" --resolution DONE
}

seed_blocker() {
  # A task-file edit lets the guard run by itself without the relation flag.
  page="$repo/.trail/tasks/APP/$parent.md"
  awk -v peer="$blocker" '/^---$/ && ++n == 2 { print "blocked_by:"; print "  - " peer } { print }' "$page" >"$work/edited"
  mv "$work/edited" "$page"
  show_blocker
}

t init >/dev/null
t project create APP --name "App" >/dev/null
parent_id=$(new_task -t "Prepare the release" --desc "After the release, reconcile the lantern inventory.")
subtask_id=$(new_task -t "Write the checklist" --parent "$parent_id")
blocker_id=$(new_task -t "Confirm warehouse access")
parent=$(current_key "$parent_id")
subtask=$(current_key "$subtask_id")
blocker=$(current_key "$blocker_id")
t task pickup "$parent" >/dev/null

case "${2:-all}" in
  search) find_parent -q 'lantern inventory' ;;
  regex) find_parent --regex -q 'LANTERN +inven(tory|tion)\.' ;;
  owner) show_owner ;;
  relations)
    set_blocker
    clear_blocker
    ;;
  blocker-guard)
    seed_blocker
    refuse_blocked_review
    ;;
  subtask-guard)
    review "$parent"
    refuse_open_subtask
    ;;
  all)
    find_parent -q 'lantern inventory'
    find_parent --regex -q 'LANTERN +inven(tory|tion)\.'
    show_owner
    set_blocker
    refuse_blocked_review
    t task complete "$blocker" --resolution WONTFIX >/dev/null
    review "$parent"
    refuse_open_subtask
    review "$subtask"
    t task complete "$subtask" --resolution DONE >/dev/null
    t task complete "$parent" --resolution DONE >/dev/null
    done_parent=$(show_parent)
    printf '%s\n' "$done_parent" | jq -e '.status == "COMPLETE" and .resolution == "DONE"' >/dev/null ||
      fail "Expected $parent to be complete with resolution DONE"
    clear_blocker
    ;;
  *) fail "Unknown section: $2" ;;
esac

printf 'daily-work acceptance: ok\n'
