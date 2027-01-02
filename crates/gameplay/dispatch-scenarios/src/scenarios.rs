//! The test modules of `oteryn-gameplay-dispatch` at their original module paths, linked against
//! the opened copy of its library (`oteryn-gameplay-dispatch-open`).
//!
//! `OTERYN_DISPATCH_PG_SHARD` and `OTERYN_DISPATCH_PG_UNITS` select the cases as they do for
//! `cargo test -p oteryn-gameplay-dispatch --lib`.
// As in the original package: the PostgreSQL cases nest futures of several packages.
#![recursion_limit = "256"]
// The original package checks these sources; here they only have to compile and run.
#![allow(warnings, clippy::all)]
#![allow(
    clippy::await_holding_lock,
    clippy::dbg_macro,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::unwrap_used
)]

include!(env!("OTERYN_DISPATCH_MIRROR"));
