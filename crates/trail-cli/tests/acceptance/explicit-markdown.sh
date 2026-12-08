#!/usr/bin/env sh
set -eu
: "${TRAIL:?Set TRAIL to the release binary}"

work=$(mktemp -d)
work=$(cd "$work" && pwd -P)
trap 'rm -rf "$work"' EXIT
mkdir "$work/temporary"
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 TMPDIR="$work/temporary"
export TRAIL

t() {
	"$TRAIL" -C "$work/left" "$@"
}

setup() {
	git init -q "$work/$1"
	git -C "$work/$1" config user.name 'Test Editor'
	git -C "$work/$1" config user.email 'test@example.com'
	git -C "$work/$1" remote add origin "$work/origin.git"
}

no_mirror() {
	if [ -e "$work/$1/.trail/tasks" ]; then
		printf 'Unexpected live task directory in %s\n' "$1" >&2
		exit 1
	fi
}

git init --bare -q "$work/origin.git"
setup left
setup right
t init >/dev/null
t project create APP --name App >/dev/null
key=$(t -f json task create -p APP -t 'First task' | jq -er .key)
t md show "$key" >"$work/base.md"
no_mirror left

export DEMO_BASE="$work/base.md" DEMO_KEY="$key" DEMO_REPO="$work/left"
cat >"$work/editor" <<'SH'
#!/usr/bin/env sh
set -eu
cmp "$DEMO_BASE" "$1"
"$TRAIL" -C "$DEMO_REPO" task update "$DEMO_KEY" --priority HIGH >/dev/null
printf '\nNotes from the editor.\n' >>"$1"
SH
chmod +x "$work/editor"
t md edit "$key" --editor "$work/editor"
t -f json task show "$key" | jq -e '.priority == "HIGH" and (.body | contains("Notes from the editor."))' >/dev/null
t -f json task history "$key" | jq -e 'any(.[]; .source == "manual_edit")' >/dev/null

export DEMO_DRAFT_PATH="$work/draft-path"
cat >"$work/invalid-editor" <<'SH'
#!/usr/bin/env sh
set -eu
printf '%s\n' "$1" >"$DEMO_DRAFT_PATH"
printf '%s\n' '---' 'title: [' '---' >"$1"
SH
chmod +x "$work/invalid-editor"
t md show "$key" >"$work/before-refusal.md"
if t md edit "$key" --editor "$work/invalid-editor" >"$work/stdout" 2>"$work/stderr"; then
	printf '%s\n' 'Trail accepted an invalid draft.' >&2
	exit 1
fi
IFS= read -r draft <"$DEMO_DRAFT_PATH"
case $draft in
"$TMPDIR"/*) : ;;
*)
	printf 'Draft escapes the demo directory: %s\n' "$draft" >&2; exit 1
	;;
esac
grep -qF "$draft" "$work/stderr"
grep -qxF 'title: [' "$draft"
t md show "$key" >"$work/after-refusal.md"
cmp "$work/before-refusal.md" "$work/after-refusal.md"

old_file="$work/left/.trail/tasks/APP/$key.md"
mkdir -p "$(dirname "$old_file")"
printf '%s\n' 'Old Markdown file. Leave it alone.' >"$work/old-file"
cp "$work/old-file" "$old_file"
t task show "$key" >/dev/null
t task update "$key" --priority LOW >/dev/null
t sync --push >/dev/null
cmp "$work/old-file" "$old_file"
"$TRAIL" -C "$work/right" sync >/dev/null
no_mirror right

t md export "$work/export"
t md show "$key" >"$work/current.md"
cmp "$work/current.md" "$work/export/$key.md"
printf '%s\n' 'A local change to the exported file.' >"$work/export-marker"
cp "$work/export-marker" "$work/export/$key.md"
if t md export "$work/export" >"$work/stdout" 2>"$work/stderr"; then
	printf '%s\n' 'Trail overwrote an existing export.' >&2
	exit 1
fi
grep -qF "$work/export" "$work/stderr"
cmp "$work/export-marker" "$work/export/$key.md"
printf '%s\n' 'Verified exact Markdown bytes, concurrent edits, draft recovery, mirror retirement, and no-clobber export.'
printf '%s\n' 'explicit-markdown acceptance: ok'
