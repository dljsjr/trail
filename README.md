<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-dark.svg?rev=HEAD">
    <source media="(prefers-color-scheme: light)" srcset="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-light.svg?rev=HEAD">
    <img alt="Trail — Git-native task tracking" src="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-light.svg?rev=HEAD" width="480">
  </picture>
</p>

# Trail

Trail is a task tracker that lives in your Git repository, for anyone who works in one: alone, with a team, or alongside coding agents. You can change a task with a command or open it as Markdown in your editor. Both work on the same Git data.

This repository's home is at <https://git.dougstephen.dev/trail/trail>; other hosts like GitHub are read-only mirrors.

## Why Trail

Tasks belong next to the code they describe: versioned with the project, there when you are offline, and readable without an account on some service. Committing task files to your code branches gets you that, at a cost. Every status change becomes a change in your commits, and two clones can hand out the same task number before they sync.

Trail keeps its data in a Git ref of its own, `refs/trail/data`, so tasks never show up in your commits or your diffs. The idea comes from tools such as [git-bug](https://github.com/git-bug/git-bug), [git-appraise](https://github.com/google/git-appraise), and [git-pad](https://github.com/kwhkim/git-pad), which keep issues and reviews in custom refs. Task ids are random, so clones and forks create tasks without colliding. `trail sync` merges their changes, and when two edits change the same value, both survive as a visible conflict rather than one silently replacing the other.

I wanted an editor interface for the same reason I use Magit. A buffer can act on Git without being the source of truth. `trail md edit` opens a draft where you can change a status, rewrite a title, or resolve a conflict. Trail records the edit when the editor closes. You can also use the command line for every ordinary change; no editor or agent is required.

On top of that sit the work-management rules a project needs: statuses with a review step, bugs and subtasks, blockers, and resolutions.

```text
$ trail task create -p APP -t "Import crashes on empty files" -k BUG --priority HIGH
APP-hwec: Import crashes on empty files
Status:     NOT STARTED
Priority:   HIGH
Kind:       BUG
Project:    APP
Assignee:   UNASSIGNED
Reporter:   Ada Lovelace
Created:    2026-12-04T20:49:39.925Z
Updated:    2026-12-04T20:49:39.925Z
$ git status --short
```

The task data sits in its own ref, so `git status` has nothing to report.

## Before you start

- Trail has no release yet. You build it from source, the command set is still small (see [Limits](#limits)), and the stored format may change before the first release.
- It runs on macOS and Linux, and on WSL with the repository on the Linux file system.
- It needs a Git repository with SHA-1 object names and the default `files` ref storage. Trail refuses repositories that use SHA-256 or reftable. jj repositories work, colocated with Git or not, as long as jj stores its data in Git (the default).
- Trail is licensed under the GNU Affero General Public License, version 3 only.

## Install

[Install Trail](INSTALL.md) from source, then use its bundled skill in your agent. No plugin is required.

## First steps

Set up Trail in a repository, create a project, and file a task:

```text
$ trail init
Initialized Trail in /private/tmp/readme-demo.PkZX/app/.git
$ trail project create APP --name "Example app"
APP: Example app
Created:      2026-12-04T20:49:39.893Z
Updated:      2026-12-04T20:49:39.893Z
$ trail task create -p APP -t "Import crashes on empty files" -k BUG --priority HIGH
APP-hwec: Import crashes on empty files
…
$ trail task list
APP-hwec  BUG  NOT STARTED  HIGH  Import crashes on empty files
```

`APP-hwec` is the task's display key: the project key and the shortest unique prefix of the task's ID.

Mention a task by key in a title or body, and Trail shows the citation using that task's current key. Mentions in Markdown code stay as written.

Trail creates your identity from your Git `user.name` and `user.email` on your first write. It records your changes under that identity. `UNASSIGNED` means nobody owns the task.

Text and Markdown output use the same identity labels. If the name is unambiguous, Trail shows it alone. Otherwise, Trail adds a short ID prefix or shows the full ID. JSON output always includes the full ID.

Find tasks with `trail task list -q 'empty files'`. Trail searches the current task text and the fields in each task's Markdown. It ranks matches by relevance. To match a pattern instead, use a regular expression: `trail task list -q 'empty|blank' --regex`.

### Read and edit Markdown

`trail md show` prints a task as Markdown without creating a file.

```text
$ trail md show APP-hwec
---
title: Import crashes on empty files
project: APP
kind: BUG
assignee: UNASSIGNED
priority: HIGH
reporter: Ada Lovelace
status: NOT STARTED
created_at: 2026-12-04T20:49:39.925Z
updated_at: 2026-12-04T20:49:39.925Z
---
```

Run `trail md edit APP-hwec` to open that document in your editor. Trail uses `VISUAL` or `EDITOR`, unless you pass an executable with `--editor`. If your editor normally returns immediately, set its wait option before running the command. The YAML between the `---` lines holds the fields. Change the status, save the draft, and close the editor to record the edit:

```text
$ trail task list
APP-hwec  BUG  IN PROGRESS  HIGH  Import crashes on empty files
$ trail task history APP-hwec
…
2026-12-04T20:49:50.475Z  manual_edit  Ada Lovelace
  status: IN PROGRESS
```

If Trail refuses the edit, it reports why and gives you the draft's path. It leaves files from the old `.trail/tasks/` mirror alone.

For file-based search, export a snapshot to a new directory with `trail md export /tmp/app-tasks`, then run `rg 'empty files' /tmp/app-tasks`. Trail does not read changes from the export. If writing the export fails, it can leave an incomplete directory. Use a new directory when you retry.

## Common jobs

### Share tasks with other clones

`trail sync` fetches Trail data from the repository's remotes and merges it. `trail sync --push` also pushes it, as a custom ref (`refs/trail/data`), which the remote host must accept; GitHub does. A fresh clone picks up the existing data on its first sync.

When two clones change the same value without seeing each other's change, the merge keeps both and shows a conflict. Here one clone set the priority to `LOW` and another to `MEDIUM`:

```text
$ trail sync
Synced Trail data with Git remote `origin`.
$ trail task show APP-hwec
APP-hwec: Import crashes on empty files
…
Conflicts:
  priority
    Base: HIGH
    Side 1: LOW
    Side 2: MEDIUM
```

`trail md show` shows the same conflict as a block of diff3 markers. Open it with `trail md edit` to resolve it in your editor. Replace the block with the value you want, or run `trail task update APP-hwec --priority LOW`, and the conflict closes.

### Move a task

To move `APP-hwec` to project `WEB`, run `trail task move APP-hwec --project WEB`. Its subtasks follow it. To put it under another task, run `trail task move APP-hwec --parent APP-k3x9`. The task keeps its ID when its display key changes.

In `trail md edit`, change `parent` to move the task under another task. To move a subtask to the top level, remove `parent` and set `project`. When the task has no `parent` line, change `project` to move it to another project.

### Rename a project

To change a project's key and name, run `trail project update APP --key WEB --name "Web app"`. You can give either flag on its own. Changing the project key also changes its tasks' display keys.

### Work through a task

`trail task pickup APP-hwec` starts a task and assigns it to you, `trail task update APP-hwec -s "NEEDS REVIEW"` submits it, and `trail task complete APP-hwec --resolution DONE` closes it. Statuses are `NOT STARTED`, `IN PROGRESS`, `NEEDS REVIEW`, and `COMPLETE`; kinds are `TASK`, `BUG`, and `SUBTASK` (with `--parent`); priorities are `LOW`, `MEDIUM`, and `HIGH`; resolutions are `DONE` and `WONTFIX`. `trail <command> --help` lists every option.

To make `APP-hwec` wait for another task, run `trail task update APP-hwec --blocked-by APP-k3x9`, replacing `APP-k3x9` with the blocker's key. Each relation option replaces its own list. Use `--blocked-by ''` to clear the blockers without changing dependencies or related tasks.

An open blocker prevents review and completion as `DONE`. It does not prevent closing a task as `WONTFIX`. An open subtask prevents either kind of completion. These checks also apply when you edit a task with `trail md edit`.

### Read tasks from a script

Every command takes `-f json`, which is also the easiest form for an agent to read. A value that doesn't exist has no key, and lists are always present, even when empty.

### Repair a workflow conflict

Two clones can each make a valid change that breaks a rule when combined. For example, one clone closes a parent while another creates an open subtask. Sync keeps both changes. `trail task show` and the Markdown files for both tasks explain the problem. Reopen the parent or finish the subtask to clear the rule conflict. Deleting the generated comment does not change the task. An existing violation does not prevent repairs or unrelated edits.

`trail task show -f json` reports these violations in `rule_conflicts`. They are separate from conflicts over field values and do not add anything to task history.

## Limits

- Every command reads the whole store, so commands get slower as the store grows into the tens of thousands of tasks.
- There is no web or terminal board. Use `trail md` for Markdown and `-f json` for structured output.

If you want different trade-offs: [git-bug](https://github.com/git-bug/git-bug) keeps its data in Git refs and merges without conflicts, but it has no files to edit and no subtasks, blockers, or review step. [Backlog.md](https://github.com/MrLesk/Backlog.md) keeps tasks as files in your code branches. [Beads](https://github.com/steveyegge/beads) is built for coding agents and stores its data in Dolt rather than Git; Trail aims to be a conventional tool instead: one binary, plain Git, no services, and as useful to a person working alone as to an agent.

## Documentation

- [Development](docs/development.md): building, testing, and the conventions of this repository.

## License

Trail is licensed under the GNU Affero General Public License, version 3 only (SPDX: `AGPL-3.0-only`). See [LICENSE](LICENSE).
