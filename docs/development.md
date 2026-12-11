# Development

This guide covers building Trail from source, running its checks, and the conventions the code follows. The repository's home is <https://git.dougstephen.dev/trail/trail>.

## Toolchain

`rust-toolchain.toml` pins the Rust version, with `rustfmt` and `clippy`; `rustup` installs it the first time you build. The checks also need two Cargo tools:

```sh
cargo binstall cargo-nextest cargo-deny
```

`cargo install cargo-nextest cargo-deny` works too, but builds them from source.

## Build and run

```sh
cargo build
cargo run -q --bin trail -- --help
```

The binary is `trail`, in the `trail-cli` crate.

## Tests

Run tests with nextest:

```sh
cargo nextest run --workspace
cargo nextest run -p trail-conflict-detect
```

nextest does not run doctests, so tests never live in doc comments. Each crate has at most one integration-test binary, `tests/it/main.rs`, with the tests in modules beside it. Many tests build real Git and jj repositories with the `git` and `jj` commands, so both need to be on your `PATH`.

For the concurrent write test, put a C compiler (`cc`) on your `PATH`. The test loads a library at process startup via `DYLD_INSERT_LIBRARIES` on macOS or `LD_PRELOAD` on Linux.

The end-to-end acceptance scripts in `crates/trail-cli/tests/acceptance/` run inside the suite, from `trail-cli`'s integration tests.

## Checks before a commit

Before a commit, run:

```sh
cargo xtask ci
```

This runs the workspace tests, Clippy with warnings treated as errors, the format check, and `cargo deny --offline check`. It runs all four checks even if one fails. If any fail, it names them and exits with a nonzero status.

`cargo deny --offline` uses a local copy of the advisory database. Fetch or refresh it with `cargo deny fetch`.

## How the code is organized

The workspace is many very small crates under `crates/`, each with one job. A crate that gains a second job is split, and two crates that always change together are merged. Small crates keep each public interface narrow and incremental builds fast.

Every crate declares a layer in its manifest:

```toml
[package.metadata.trail]
layer = "domain"
```

The layers, from the bottom: `storage` (Git objects, refs, and the stored log), `core` (operations, logs, projection, conflict detection), `domain` (tasks, projects, identities, task Markdown, and the commands), and `cli`. A crate depends only on crates of its own layer or below. Crates that never ship, such as test fixtures and benchmarks, use the layer `none`, and a shipped crate may take one only as a dev-dependency. A test in `trail-workspace-checks` enforces the layers.

`trail-task-md` reads and writes task Markdown. `trail-md-edit` finds changes in a draft or explains why Trail refuses it. The CLI writes Markdown exports to disk.

Shared settings and dependency versions live in the root `Cargo.toml` (`[workspace.package]`, `[workspace.dependencies]`), and every crate inherits them.

## Conventions

- Work test-first: write a failing test, make it pass, then refactor.
- Shipped code does not panic. The workspace denies clippy's `unwrap_used`, `expect_used`, `panic`, `unreachable`, `todo`, and `unimplemented`, and every crate's manifest takes them with `[lints] workspace = true`, which `trail-workspace-checks` enforces. Tests may unwrap. Map indexing (`map[&key]`) has no lint, so avoid it by hand: use `get` with an error, or a type that guarantees the key. Slice indexing is fine when the bound is checked in the same function or guaranteed by construction (`windows(2)`, `chunks_exact`, a fixed-size array), not when the index comes from another structure's data. If a panic can't happen, change the code so the call isn't needed: a type that can't hold the bad state, a pattern that matches it, or an error.
- In shipped code, only two crates start processes. `trail-transport` runs `git fetch` and `git push`. `trail-editor` runs the editor for `trail md edit`. Clippy's `disallowed-methods` enforces this boundary. The development-only `xtask` crate runs Cargo.
- Absence is never a value. A field without a value is `None` in code, a missing key in JSON output, and a missing line in a task file, never `null` or a magic word.
- Parse input once at the boundary into types that can only hold valid values, and decode stored data strictly: an unknown member or value is damage, not something to skip.
- Messages that Trail prints follow one house style, modeled on jj's: `Error: …`, then `Caused by:` lines, then an optional `Hint: …`, each a plain sentence.
- Comments explain why, not what, and state the reason itself rather than pointing to a document elsewhere.

## Version control and tasks

The repository uses jj colocated with Git; plain Git works too. Commit subjects follow conventional commits (`feat`, `fix`, `refactor`, `test`, `docs`, `build`, `chore`) and end with the task's display key, for example `fix: keep empty sets out of stored fields (TRAIL-xqcv)`.

Trail tracks its own work with Trail. The task data is in `refs/trail/data`. With a `trail` built from this repository, `trail sync` joins it in a fresh clone, and `trail task list -p TRAIL` lists the work. Commits made before 2026-12-04 cite task keys from before a one-time change of the storage format; those keys still resolve to the same tasks.
