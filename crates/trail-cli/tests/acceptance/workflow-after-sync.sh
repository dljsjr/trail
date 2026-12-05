#!/usr/bin/env sh
# Usage: sh crates/trail-cli/tests/acceptance/workflow-after-sync.sh /absolute/path/to/trail
set -eu

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

if [ "$#" -eq 0 ] && [ -n "${TRAIL:-}" ]; then
  set -- "$TRAIL"
fi
[ "$#" -eq 1 ] || fail "Pass the absolute path to trail"
trail=$1
case "$trail" in
/*) [ -x "$trail" ] || fail "Not executable: $trail" ;;
*) fail "Use an absolute path to trail: $trail" ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_CONFIG_COUNT
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 XDG_CONFIG_HOME="$work/xdg"
git config --file "$GIT_CONFIG_GLOBAL" user.name "Demo User"
git config --file "$GIT_CONFIG_GLOBAL" user.email demo@example.com

t() {
  clone=$1
  shift
  "$trail" -C "$work/$clone" "$@"
}

tip() {
  git -C "$work/$1" rev-parse refs/trail/data
}

history() {
  t "$1" -f json task history "$2"
}

frontmatter_comments() {
  awk '/^---$/ && ++delimiters == 2 { exit } delimiters == 1 && /^#/' "$1"
}

git init -q --bare --initial-branch=main "$work/remote.git"
git init -q --initial-branch=main "$work/a"
git -C "$work/a" commit -q --allow-empty -m "Start the fixture"
git -C "$work/a" remote add origin "$work/remote.git"
git -C "$work/a" push -q origin main
git clone -q "$work/remote.git" "$work/b"

t a init >/dev/null
t a project create APP --name "App" >/dev/null
created=$(t a -f json task create -p APP -t "Prepare the release")
parent_id=$(printf '%s\n' "$created" | jq -er '.id')
t a sync --push >/dev/null
t b sync >/dev/null

t a task complete "$parent_id" --resolution DONE >/dev/null
created=$(t b -f json task create -p APP -t "Write the checklist" --parent "$parent_id")
child_id=$(printf '%s\n' "$created" | jq -er '.id')
parent_before=$(history a "$parent_id")
child_before=$(history b "$child_id")

t a sync --push >/dev/null
merge=$(t b -f json sync --push)
printf '%s\n' "$merge" | jq -e '.integrated == 1 and .pushed == 1' >/dev/null ||
  fail "B did not integrate and publish the two writes: $merge"
follow=$(t a -f json sync)
printf '%s\n' "$follow" | jq -e '.integrated == 1' >/dev/null || fail "A did not integrate B's data: $follow"
merged_tip=$(tip b)
[ "$(tip a)" = "$merged_tip" ] && [ "$(tip remote.git)" = "$merged_tip" ] || fail "The Trail data tips differ after sync"

parent_json=$(t b -f json task show "$parent_id")
child_json=$(t b -f json task show "$child_id")
parent=$(printf '%s\n' "$parent_json" | jq -er '.key')
child=$(printf '%s\n' "$child_json" | jq -er '.key')
printf '%s\n' "$parent_json" | jq -e '.status == "COMPLETE" and .resolution == "DONE" and .conflicts == []' >/dev/null ||
  fail "Sync did not preserve the completed parent $parent without a field conflict"
printf '%s\n' "$child_json" | jq -e --arg parent "$parent" \
  '.status == "NOT STARTED" and .kind == "SUBTASK" and .parent == $parent and .conflicts == []' >/dev/null ||
  fail "Sync did not preserve the open subtask $child of $parent without a field conflict"

parent_merged=$(history b "$parent_id")
child_merged=$(history b "$child_id")
for pair in parent child; do
  case "$pair" in
  parent) before=$parent_before after=$parent_merged ;;
  child) before=$child_before after=$child_merged ;;
  esac
  printf '%s\n' "$after" | jq -e --argjson before "$before" 'map(.id) == ($before | map(.id))' >/dev/null ||
    fail "Sync changed the $pair's operation history"
done
printf 'Sync kept both writes without adding task history: %s is COMPLETE/DONE; %s is its NOT STARTED subtask.\n' "$parent" "$child"

diagnostic=$(printf "Task \`%s\` is complete while subtask \`%s\` is open." "$parent" "$child")

check_conflict() {
  checkout=$1
  entity=$2
  key=$3
  shown=$(t "$checkout" task show "$entity")
  if ! printf '%s\n' "$shown" | grep -qxF 'Rule conflicts:'; then
    printf '%s\n' "$shown" >&2
    fail "Missing Rule conflicts section for $key in $checkout"
  fi
  printf '%s\n' "$shown" | grep -Fq "$diagnostic" || fail "Missing workflow diagnostic for $key in $checkout text"
  json=$(t "$checkout" -f json task show "$entity")
  printf '%s\n' "$json" | jq -e --arg parent "$parent" --arg child "$child" \
    '.rule_conflicts == [{kind: "open_subtask", parent: $parent, subtask: $child}] and .conflicts == []' >/dev/null ||
    fail "Wrong workflow diagnostic for $key in $checkout JSON: $json"
  comments=$(frontmatter_comments "$work/$checkout/.trail/tasks/APP/$key.md")
  printf '%s\n' "$comments" | grep -Fq "$diagnostic" || fail "Missing workflow diagnostic for $key in $checkout file"
}

check_conflict b "$parent_id" "$parent"
check_conflict b "$child_id" "$child"

git clone -q "$work/remote.git" "$work/c"
join=$(t c -f json sync)
printf '%s\n' "$join" | jq -e '.joined == true' >/dev/null || fail "C did not join Trail data: $join"
check_conflict c "$parent_id" "$parent"
check_conflict c "$child_id" "$child"
[ "$(tip c)" = "$merged_tip" ] || fail "Showing diagnostics moved Trail data in C"

# Leave the generated comment in the edited bytes; only the changed fields can fix the rule.
child_file="$work/c/.trail/tasks/APP/$child.md"
awk '
  /^---$/ { delimiters++ }
  delimiters == 1 && /^status: NOT STARTED$/ { print "status: COMPLETE\nresolution: DONE"; changed++; next }
  { print }
  END { if (changed != 1) exit 1 }
' "$child_file" >"$work/edited.md" || fail "No open status to edit in $child's frontmatter"
mv "$work/edited.md" "$child_file"

# Show the parent before issuing any command that names the edited child.
repaired=$(t c task show "$parent_id")
repaired_tip=$(tip c)
[ "$repaired_tip" != "$merged_tip" ] || fail "Showing $parent did not import the repair to $child"
if printf '%s\n' "$repaired" | grep -qxF 'Rule conflicts:'; then
  fail "Showing $parent still reports a workflow diagnostic after the repair"
fi
for key in "$parent" "$child"; do
  comments=$(frontmatter_comments "$work/c/.trail/tasks/APP/$key.md")
  if printf '%s\n' "$comments" | grep -Fq "$diagnostic"; then
    fail "The repair left a stale workflow diagnostic in the file for $key"
  fi
done
shown=$(t c task show "$child_id")
if printf '%s\n' "$shown" | grep -qxF 'Rule conflicts:'; then
  fail "Showing $child still reports a workflow diagnostic after the repair"
fi
for entity in "$parent_id" "$child_id"; do
  shown=$(t c -f json task show "$entity")
  printf '%s\n' "$shown" | jq -e '.status == "COMPLETE" and .resolution == "DONE" and .rule_conflicts == []' >/dev/null ||
    fail "Expected a completed task with no workflow diagnostic: $shown"
done

[ "$(history c "$parent_id")" = "$parent_merged" ] || fail "Repairing the subtask changed the parent's history"
child_repaired=$(history c "$child_id")
printf '%s\n' "$child_repaired" | jq -e --argjson before "$child_merged" '
  ([.[] | select(.id as $id | any($before[]; .id == $id))] == $before) and
  ([.[] | select(.id as $id | all($before[]; .id != $id)) | {source, op, set}] | sort_by(.set | keys)) ==
    [{source: "manual_edit", op: "set_field", set: {resolution: "DONE"}},
     {source: "manual_edit", op: "set_field", set: {status: "COMPLETE"}}]
' >/dev/null || fail "The repair did not append only status and resolution edits: $child_repaired"
[ "$(tip c)" = "$repaired_tip" ] || fail "Reading the repaired tasks moved Trail data"

printf 'workflow-after-sync acceptance: ok\n'
