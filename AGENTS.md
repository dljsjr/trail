# Trail

Trail is a task tracker that keeps its tasks in Git, written in Rust as a workspace of many small crates. Before you change code, read `docs/development.md`: it has the toolchain, the checks, the crate layers, and the code conventions. This file lists what agents get wrong.

## Commands

- Run tests with `cargo nextest run`, never `cargo test`. Start narrow (`cargo nextest run -p <crate>`), then run the whole workspace.
- nextest skips doctests, so never put a test in a doc comment; it would never run.
- A change is ready to commit when `cargo xtask ci` passes.

## Boundaries

- No panics in shipped code; clippy denies the panic lints. It cannot see map indexing (`map[&key]`) or indexes taken from another structure's data, so never write those either. Don't silence a lint with `allow`; change the code so the call isn't needed.
- Never store or print `null` for "no value": use `Option`, a missing JSON key, or a missing task-file line.
- Comments, crate descriptions, and test names never cite design documents or their section numbers. State the reason itself.
- A new crate declares its `layer` in `[package.metadata.trail]`, takes `[lints] workspace = true`, inherits versions from the root manifest, and keeps at most one integration-test binary (`tests/it/main.rs`).

## Conventions

- Work test-first: a failing test that fails for the right reason, then the code, then the refactor. Every behavior has a test that fails without it.
- Write no code for a feature that doesn't exist yet: no reader, option, or extension point without a writer or a user in the same change.
- Prefer deleting and narrowing to adding and generalizing. Keep each crate to one job and its public interface small.
- Maintainability is the most valuable outcome of a cleanup, ahead of bug fixes and performance: code that is easy to read and reason about is easier to make correct, debug, and optimize. Never rank a refactor low because its payoff is "only" maintainability.
- Design decisions stay revisable. Record each with its reasons and what would make us reverse it. When a decision starts to need machinery out of proportion to its value, propose reversing it instead of building around it. A past sign-off is never a reason to keep a decision.
- A number in a design document (a budget, a size, a threshold) names its source. Mark a number that an agent proposed as a proposal until the maintainer confirms it.

## Version control

- The repository is jj colocated with Git. If `.jj/` exists, use jj, not git.
- Commit subjects are conventional (`feat`, `fix`, `refactor`, `test`, `docs`, `build`, `chore`) and end with the task's display key, for example `fix: keep empty sets out of stored fields (TRAIL-xqcv)`.

## Tasks

- This repository tracks its work with Trail itself, in `refs/trail/data`. Build `trail` from this checkout (`cargo run -q --bin trail -- task list -p TRAIL`); in a fresh clone, run `trail sync` first.
- Task keys in commits before 2026-12-04 are from before a storage format change; they still resolve to the same tasks.
