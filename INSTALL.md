# Install Trail

Build Trail from this repository, then install the skill that comes with the binary. You do not need a harness plugin. Trail runs on macOS and Linux, and on WSL with the repository on the Linux file system.

If you are setting this up for someone else, get their approval before installing outside the checkout. Do not run `trail init` to test the installation in a repository that may already have a board.

## Install the binary

You need `cargo` and `rustup`. Rustup selects the toolchain pinned in `rust-toolchain.toml`.

```sh
git clone https://git.dougstephen.dev/git/trail/trail
cd trail
cargo install --locked --path crates/trail-cli
trail --help
```

Or install straight from the repository without a checkout. It is public over HTTPS and needs no account. Add `--rev <commit>` to install a specific revision:

```sh
cargo install --locked --git https://git.dougstephen.dev/git/trail/trail trail-cli
```

By default, Cargo puts `trail` in `~/.cargo/bin`. If `trail --help` does not show `-C, --directory` and `skill`, use `command -v trail` to find which executable your shell picked. Make sure the directory that holds the new binary comes first on `PATH`.

## Install the agent skill

```sh
trail skill install --global --agent agents --agent claude-code
```

- `--agent agents` writes `~/.agents/skills/trail/` for Pi, Sandpiper, Codex and other agents that read the shared skills directory.
- `--agent claude-code` writes `~/.claude/skills/trail/` for Claude Code.

Pass only the options for the agents you use. Without `--global`, Trail uses the directories under the current directory or `-C`. Run `trail skill` to read the skill without installing it.

The installer reports what it did at each path. It does not change harness settings. If you still install a legacy Trail plugin that supplies a skill named `trail`, remove that plugin before starting a new agent session. The new skill does not migrate boards. Keep the legacy executable available for any board that has not moved yet.

## Update

Update your checkout, then run `cargo install --locked --path crates/trail-cli` again. Repeat the skill install command for the same destinations. Trail leaves identical copies alone and updates copies that it installed and that nobody edited. If Trail detects an edited copy before replacing it, it reports the path and leaves the file intact. Use `--force` only if you want Trail to replace that copy. When Trail replaces a file, it keeps the previous bytes in a private `.trail-skill-previous-*` directory next to the installed skill. This also preserves edits saved just before the replacement.
