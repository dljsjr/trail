#!/usr/bin/env sh
# Usage: sh import-legacy.sh /absolute/path/to/trail
# Optional LEGACY_TRAIL validates the fixture natively; optional SPRINT5_TRAIL
# verifies that the older Rust executable stops on imported Trail data.
set -eu

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

absolute_executable() {
  case $1 in
    /*) [ -x "$1" ] || fail "Not executable: $1" ;;
    *) fail "Use an absolute path to the executable: $1" ;;
  esac
}

if [ "$#" -eq 0 ] && [ -n "${TRAIL:-}" ]; then
  set -- "$TRAIL"
fi
[ "$#" -eq 1 ] || fail 'Pass the absolute path to Rust Trail'
trail=$1
absolute_executable "$trail"
for optional in "${LEGACY_TRAIL:-}" "${SPRINT5_TRAIL:-}"; do
  if [ -n "$optional" ]; then
    absolute_executable "$optional"
  fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_CONFIG_COUNT
unset GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_CONFIG_PARAMETERS
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 XDG_CONFIG_HOME="$work/xdg"
git config --file "$GIT_CONFIG_GLOBAL" user.name 'Migration Test'
git config --file "$GIT_CONFIG_GLOBAL" user.email migration@example.com

src=$work/source
dest=$work/destination
path=.trail/tasks
parent=$path/APP/APP-1.md
subtask=$path/APP/APP-1/APP-2.md
project=$path/APP/PROJECT.md

git init -q --initial-branch=main "$src"
mkdir -p "$src/$path/APP/APP-1"
# Captured from legacy initialize, project create, task create, and task update.
cat >"$src/.trail/config.json" <<'EOF'
{
  "version": 3,
  "tasks_dir": ".trail/tasks",
  "version_control": {
    "enabled": true,
    "mode": {"branch": "@"}
  }
}
EOF
cat >"$src/$project" <<'EOF'
---
key: APP
name: "Application"
description: "Release planning"
when_to_read: "Application release work"
status: active
created_at: 2026-12-05T02:44:08.147Z
---

# Application

## Purpose

## Scope

## Related Projects
EOF
cat >"$src/$parent" <<'EOF'
---
title: "Prepare the release"
status: IN PROGRESS
kind: TASK
priority: HIGH
assignee: "Alex Owner"
reporter: "Terry Reporter"
created_at: 2026-12-05T02:44:08.274Z
updated_at: 2026-12-05T02:44:08.511Z
---

# Prepare the release

---

# Activity Log

## 2026-12-05T02:44:08.511Z

- **status**: NOT STARTED → IN PROGRESS
- **assignee**: UNASSIGNED → Alex Owner
EOF
cat >"$src/$subtask" <<'EOF'
---
title: "Write the checklist"
status: NOT STARTED
kind: SUBTASK
priority: MEDIUM
assignee: UNASSIGNED
reporter: "Terry Reporter"
created_at: 2026-12-05T02:44:08.401Z
updated_at: 2026-12-05T02:44:08.401Z
related:
  - APP-1
---

# Write the checklist

See APP-1 before shipping.
EOF

git -C "$src" add -- .trail
git -C "$src" commit -qm 'Commit the legacy tasks'
commit=$(git -C "$src" rev-parse HEAD)
for file in "$parent" "$subtask" "$project"; do
  git -C "$src" show "$commit:$file" >"$work/blob"
  cmp -s "$work/blob" "$src/$file" || fail "Fixture does not match the committed $file"
done
if [ -n "${LEGACY_TRAIL:-}" ]; then
  "$LEGACY_TRAIL" -d "$src" -f json project list >"$work/projects.json" 2>"$work/legacy-errors"
  jq -e 'map(.key) == ["APP"] and .[0].name == "Application"' "$work/projects.json" >/dev/null ||
    fail 'Legacy Trail did not read the expected project metadata'
  "$LEGACY_TRAIL" -d "$src" -f json task list -p APP >"$work/tasks.json" 2>>"$work/legacy-errors"
  jq -e 'map(.key) | sort == ["APP-1", "APP-2"]' "$work/tasks.json" >/dev/null ||
    fail 'Legacy Trail did not read both tasks'
  "$LEGACY_TRAIL" -d "$src" -f json task show APP-2 >"$work/subtask.json" 2>>"$work/legacy-errors"
  jq -e '.[0] | .kind == "SUBTASK" and .parent == "APP-1" and .related == ["APP-1"] and
    .description == "See APP-1 before shipping."' "$work/subtask.json" >/dev/null ||
    fail 'Legacy Trail did not read the expected subtask, relation, and description'
  [ ! -s "$work/legacy-errors" ] || {
    grep . "$work/legacy-errors" >&2
    fail 'Legacy Trail warned about its fixture'
  }
  printf 'Legacy Trail validated the project, parent, subtask, relation, and body reference.\n'
fi
printf 'Committed fixture: %s at %s\n' "$commit" "$path"

# Leave an otherwise valid board with one bad task in another commit.
git -C "$src" switch -q -c invalid
awk '{sub(/^status: NOT STARTED$/, "status: INVALID"); print}' "$src/$subtask" >"$work/bad-task"
mv "$work/bad-task" "$src/$subtask"
git -C "$src" commit -qam 'Put an invalid task in a second snapshot'
invalid=$(git -C "$src" rev-parse HEAD)
git -C "$src" switch -q main

# Reading the working copy instead of the requested commit must give the wrong body.
awk '{sub(/See APP-1 before shipping\./, "Uncommitted changes must not be imported."); print}' "$src/$subtask" >"$work/dirty"
mv "$work/dirty" "$src/$subtask"

git init -q --bare --initial-branch=main "$work/remote.git"
git init -q --initial-branch=main "$dest"
git -C "$dest" commit -q --allow-empty -m 'Start the destination'
git -C "$dest" remote add origin "$work/remote.git"
git -C "$dest" push -q origin main
"$trail" -C "$dest" init >/dev/null

snapshot() (
  cd "$1"
  git for-each-ref --format='ref %(refname) %(objectname)'
  git rev-parse HEAD
  git cat-file --batch-all-objects --batch-check='object %(objectname)'
  git config --local --list
  {
    find . -name .git -prune -o -print
    if [ -d .git/trail ] && [ "${2:-}" != 'published-only' ]; then
      find .git/trail -print
    fi
  } | LC_ALL=C sort | while IFS= read -r file; do
    printf '%s\n' "$file"
    if [ -f "$file" ]; then
      git hash-object --no-filters -- "$file"
    fi
  done
)

snapshot "$src" >"$work/source-before"
snapshot "$dest" >"$work/destination-before"
unchanged() {
  snapshot "$1" "${4:-}" >"$work/after"
  cmp -s "$2" "$work/after" || fail "$3 changed refs, objects, Git config, or files"
}

import() {
  target=$1 revision=$2 root=$3
  shift 3
  "$trail" -C "$target" -f json import-legacy --source "$src" --commit "$revision" --path "$root" "$@"
}

status=0
import "$dest" "$commit" "$path" --dry-run >"$work/plan" 2>"$work/error" || status=$?
unchanged "$src" "$work/source-before" 'Dry-run source'
unchanged "$dest" "$work/destination-before" 'Dry-run destination'
if [ "$status" -ne 0 ]; then
  grep . "$work/error" >&2 || :
  fail "Could not preview the valid committed legacy fixture (exit $status)"
fi
jq -e --arg commit "$commit" --arg path "$path" '
  .dry_run and .source == {commit: $commit, path: $path} and
  .counts == {projects:1, tasks:2, identities:2, parent_links:1,
    relations:{blocked_by:0, depends_on:0, related:1}} and
  .skipped == {projects:0, tasks:0}' "$work/plan" >/dev/null ||
  fail 'Dry-run did not identify the source and account for its project, tasks, people, and links'

refuse() {
  denied_dest=$1 denied_commit=$2 denied_path=$3 before=$4 problem=$5
  shift 5
  status=0
  import "$denied_dest" "$denied_commit" "$denied_path" "$@" >"$work/out" 2>"$work/error" || status=$?
  if [ "$status" -ne 1 ] || [ -s "$work/out" ] || ! grep -q '^Error:' "$work/error"; then
    fail "Expected $problem to be refused (exit $status) without success output"
  fi
  unchanged "$src" "$work/source-before" "$problem source"
  unchanged "$denied_dest" "$before" "$problem destination"
}

refuse_both() {
  refuse "$@" --dry-run
  cp "$work/error" "$work/preview-error"
  refuse "$@"
  cmp -s "$work/preview-error" "$work/error" || fail 'Preview and write reported different errors'
}

refuse_both "$dest" "$commit" absent "$work/destination-before" 'Missing source path'
refuse_both "$dest" "$invalid" "$path" "$work/destination-before" 'Malformed snapshot'

occupied=$work/occupied
git init -q --initial-branch=main "$occupied"
git -C "$occupied" commit -q --allow-empty -m 'Start the occupied destination'
"$trail" -C "$occupied" init >/dev/null
mkdir -p "$occupied/$path/APP"
cp "$src/$project" "$occupied/$project"
snapshot "$occupied" >"$work/occupied-before"
refuse_both "$occupied" "$commit" "$path" "$work/occupied-before" 'Occupied task directory'

refs() {
  git -C "$1" for-each-ref --format='%(refname) %(objectname)'
}

tip() {
  git -C "$1" rev-parse refs/trail/data
}

refs "$dest" | grep -v '^refs/trail/data ' >"$work/refs-before"
init_tip=$(tip "$dest")
import "$dest" "$commit" "$path" >"$work/imported"
import_tip=$(tip "$dest")
[ "$(git -C "$dest" show -s --format=%P "$import_tip")" = "$init_tip" ] ||
  fail 'Import did not publish exactly one Trail commit after initialization'
refs "$dest" | grep -v '^refs/trail/data ' >"$work/other-refs"
cmp -s "$work/refs-before" "$work/other-refs" || fail 'Import changed a non-Trail ref'
unchanged "$src" "$work/source-before" 'Import source'

check_board() {
  checkout=$1
  "$trail" -C "$checkout" -f json project list >"$work/projects"
  "$trail" -C "$checkout" -f json task list >"$work/tasks"
  "$trail" -C "$checkout" -f json task show APP-1 >"$work/p"
  "$trail" -C "$checkout" -f json task show APP-2 >"$work/c"
  jq -e 'length == 1 and (.[0] | .key == "APP" and .name == "Application" and
    .description == "Release planning" and .when_to_read == "Application release work")' \
    "$work/projects" >/dev/null || fail 'Wrong imported project metadata'
  pkey=$(jq -er '.key' "$work/p")
  ckey=$(jq -er '.key' "$work/c")
  jq -e --arg p "$pkey" --arg c "$ckey" 'map(.key) | sort == ([$p,$c] | sort)' \
    "$work/tasks" >/dev/null || fail 'Wrong imported task set'
  jq -e '.title == "Prepare the release" and .status == "IN PROGRESS" and .priority == "HIGH" and
    .kind == "TASK" and .project == "APP" and .assignee.name == "Alex Owner" and
    .reporter.name == "Terry Reporter" and .assignee.id != .reporter.id' "$work/p" >/dev/null ||
    fail 'Old parent key did not resolve to the expected fields and people'
  reporter=$(jq -er '.reporter.id' "$work/p")
  jq -e --arg parent "$pkey" --arg reporter "$reporter" '.title == "Write the checklist" and
    .status == "NOT STARTED" and .kind == "SUBTASK" and .parent == $parent and .related == [$parent] and
    .assignee.name == "UNASSIGNED" and .reporter.id == $reporter and
    (.body | startswith("See ") and endswith(" before shipping."))' "$work/c" >/dev/null ||
    fail 'Old subtask key did not resolve to the expected hierarchy, relation, body, and people'
  for key in APP-1 APP-2; do
    case $key in APP-1) file=$parent ;; APP-2) file=$subtask ;; esac
    "$trail" -C "$checkout" -f json task history "$key" >"$work/history"
    jq -e --arg commit "$commit" --arg file "$file" '[.[] | select(.op == "create")] |
      length == 1 and (.[0] | .source == "import" and .provenance == {commit:$commit,path:$file})' \
      "$work/history" >/dev/null || fail "Missing source commit and file in the import history of $key"
  done
}

check_board "$dest"
import "$dest" "$commit" "$path" >"$work/repeated"
[ "$(tip "$dest")" = "$import_tip" ] || fail 'Repeat import changed the Trail ref'
check_board "$dest"

"$trail" -C "$dest" sync --push >/dev/null
peer=$work/peer
git clone -q "$work/remote.git" "$peer"
"$trail" -C "$peer" sync >/dev/null
[ "$(tip "$peer")" = "$import_tip" ] || fail 'New clone did not join at the imported Trail commit'
check_board "$peer"

if [ -n "${SPRINT5_TRAIL:-}" ]; then
  snapshot "$dest" published-only >"$work/old-before"
  for action in read write; do
    case $action in
      read) set -- task show APP-1 ;;
      write) set -- project create OLD --name 'Older writer' ;;
    esac
    status=0
    "$SPRINT5_TRAIL" -C "$dest" -f json "$@" >"$work/old-out" 2>"$work/old-error" || status=$?
    if [ "$status" -ne 1 ] || [ -s "$work/old-out" ] ||
      ! grep -q '^Error: Trail data was written by a newer version of Trail' "$work/old-error" ||
      ! grep -qxF 'Hint: Update Trail.' "$work/old-error"; then
      fail "Older $action did not refuse imported Trail data"
    fi
    unchanged "$dest" "$work/old-before" "Older $action" published-only
  done
fi
unchanged "$src" "$work/source-before" 'Legacy source'
printf 'legacy import acceptance: ok\n'
