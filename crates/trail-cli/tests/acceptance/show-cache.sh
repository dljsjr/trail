#!/usr/bin/env sh
# Usage: TRAIL=/absolute/path/to/trail sh show-cache.sh
set -eu

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  exit 1
}

case "${TRAIL:-}" in
  /*) [ -x "$TRAIL" ] || fail "Not executable: $TRAIL" ;;
  *) fail "Set TRAIL to the absolute path to trail" ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_CONFIG_COUNT
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 XDG_CONFIG_HOME="$work/xdg"
git config --file "$GIT_CONFIG_GLOBAL" user.name "Demo User"
git config --file "$GIT_CONFIG_GLOBAL" user.email demo@example.com

t() {
  checkout=$1
  shift
  "$TRAIL" -C "$work/$checkout" "$@"
}

a() {
  git -C "$work/a" "$@"
}

tip() {
  a rev-parse refs/trail/data
}

require_cache() {
  [ -d "$cache" ] && [ -n "$(find "$cache" -type f -size +0c -print)" ] ||
    fail "Showing $key succeeded but didn't produce a local cache"
}

check_show() {
  title=$1
  before=$(tip)
  t a -f json task show "$key" >"$work/first.json"
  shown_tip=$(tip)
  if [ "${2:-}" = edited ]; then
    [ "$shown_tip" != "$before" ] || fail "The first show didn't record the Markdown edit"
  else
    [ "$shown_tip" = "$before" ] || fail "A clean show moved refs/trail/data"
  fi
  jq -e --arg key "$key" --arg title "$title" '.key == $key and .title == $title' "$work/first.json" >/dev/null ||
    fail "The first show didn't return $key with title '$title'"
  t a -f text task show "$key" >"$work/first.text"
  grep -qxF "$key: $title" "$work/first.text" || fail "Text show didn't return $key with title '$title'"
  [ "$(tip)" = "$shown_tip" ] || fail "A repeated show moved refs/trail/data"
  require_cache
  for format in json text; do
    rm -rf "$cache"
    t a -f "$format" task show "$key" >"$work/cold"
    cmp -s "$work/first.$format" "$work/cold" || fail "$format show differs after cache loss: '$title'"
  done
  [ "$(tip)" = "$shown_tip" ] || fail "A cold show moved refs/trail/data"
}

check_refusal() {
  cache_state=$1
  status=0
  t a task show "$key" >"$work/out" 2>"$work/$cache_state.err" || status=$?
  [ "$status" = 1 ] && [ ! -s "$work/out" ] || fail "Expected $cache_state show to refuse $kind Git data (exit $status)"
  [ "$(tip)" = "$invalid_tip" ] || fail "A refused show moved refs/trail/data"
}

one_log_part() {
  part=$(a ls-tree -r --name-only "$good_tip" | grep -F "/$1/") || fail "No log for item $1"
  [ "$(printf '%s\n' "$part" | wc -l)" -eq 1 ] || fail "Expected one log part for fixture item $1"
  printf '%s\n' "$part"
}

git init -q --bare --initial-branch=main "$work/origin.git"
git init -q --initial-branch=main "$work/a"
a commit -q --allow-empty -m "Start the fixture"
a remote add origin "$work/origin.git"
a push -q origin main
t a init >/dev/null
t a project create APP --name "App" >/dev/null
created=$(t a -f json task create -p APP -t "Initial title")
key=$(printf '%s\n' "$created" | jq -er '.key')
project=$(t a -f json project create PEER --name Peer)
project_id=$(printf '%s\n' "$project" | jq -er '.id')
created=$(t a -f json task create -p PEER -t "Unrelated task")
peer=$(printf '%s\n' "$created" | jq -er '.id')

cache=$(a rev-parse --path-format=absolute --git-common-dir)/trail/cache
rm -rf "$cache"
t a task show "$key" >/dev/null
require_cache
check_show "Initial title"

t a task update "$key" --title "Local update" >/dev/null
check_show "Local update"

t a sync --push >/dev/null
git clone -q "$work/origin.git" "$work/b"
t b sync >/dev/null
t b task update "$key" --title "Remote update" >/dev/null
t b sync --push >/dev/null
t a sync >/dev/null
check_show "Remote update"

file="$work/a/.trail/tasks/APP/$key.md"
sed 's/^title: Remote update$/title: Edited by hand/' "$file" >"$work/edited.md"
! cmp -s "$file" "$work/edited.md" || fail "Couldn't change the title in $key's Markdown file"
mv "$work/edited.md" "$file"
check_show "Edited by hand" edited
history=$(t a -f json task history "$key")
printf '%s\n' "$history" | jq -e 'any(.[]; .source == "manual_edit" and .op == "set_field" and .set.title == "Edited by hand")' >/dev/null ||
  fail "History didn't record the Markdown edit to $key"
printf 'The first show saw each change: local write, sync, and Markdown edit.\n'

require_cache
find "$cache" -type f -exec sh -ec 'for file do printf "not a cache\n" >"$file"; done' sh {} +
check_show "Edited by hand"
printf 'Show matched Git in text and JSON and kept the same ref after cache loss and damage.\n'

# A new tip must validate even the log of a task not shown by the command.
good_tip=$(tip)
log_path=$(one_log_part "$peer")
project_log=$(one_log_part "$project_id")
a cat-file blob "$good_tip:$log_path" >"$work/good-log"
for kind in newer corrupt dangling; do
  case "$kind" in
    newer) change='{"op":"teleport","payload":{}}' ;;
    corrupt) change='{"op":"set_field","payload":{"field":"unlisted","value":"unknown field"}}' ;;
  esac
  t a task show "$key" >/dev/null
  require_cache
  invalid_tip=$(
    export GIT_INDEX_FILE="$work/index"
    a read-tree "$good_tip"
    if [ "$kind" = dangling ]; then
      a update-index --force-remove "$project_log"
    else
      jq -cS --arg entity "$peer" --argjson change "$change" \
        '. + {entity: $entity, lamport: 2} + $change' "$work/good-log" >"$work/record"
      blob=$(cat "$work/good-log" "$work/record" | a hash-object -w --stdin)
      a update-index --cacheinfo "100644,$blob,$log_path"
    fi
    tree=$(a write-tree)
    a commit-tree "$tree" -p "$good_tip" -m "Write $kind fixture data"
  )
  a update-ref refs/trail/data "$invalid_tip" "$good_tip"
  check_refusal warm
  check_refusal repeated
  cmp -s "$work/warm.err" "$work/repeated.err" || fail "Repeating the show changed the error for $kind Git data"
  rm -rf "$cache"
  check_refusal cold
  cmp -s "$work/warm.err" "$work/cold.err" || fail "Cache changed the error for $kind Git data"
  case "$kind" in
    newer)
      printf '%s\n' 'Error: Trail data was written by a newer version of Trail' 'Hint: Update Trail.' >"$work/expected.err"
      cmp -s "$work/cold.err" "$work/expected.err" || fail "Expected the update hint for a newer operation"
      ;;
    *)
      case "$kind" in
        corrupt) cause="Unknown field \`unlisted\`" ;;
        dangling) cause="refers to missing project $project_id" ;;
      esac
      if ! grep -qF "Error: Trail data is damaged: the history of item $peer isn't valid" "$work/cold.err" ||
        ! grep -qF "$cause" "$work/cold.err" ||
        grep -qxF 'Hint: Update Trail.' "$work/cold.err"; then
        fail "Expected a corruption error naming $peer: $cause"
      fi
      ;;
  esac
  a update-ref refs/trail/data "$good_tip" "$invalid_tip"
done
printf 'An old cache did not hide newer or corrupt Git data.\n'

printf 'show-cache acceptance: ok\n'
