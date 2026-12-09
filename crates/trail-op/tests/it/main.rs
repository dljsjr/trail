// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used
)]

mod encode;
mod live;
mod not_understood;
mod order;
mod placement;
mod properties;
mod rejections;
mod support;
mod timestamp;
mod understood;
