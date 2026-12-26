//! Test-only copy of `oteryn-gameplay-dispatch`: opened visibilities, `cfg(test)` hooks switched
//! on, no tests. The build script writes it; `build/convert.rs` holds the rules.
//!
//! Empty without the `scenarios` feature.
// The original package checks these sources; the copy only has to compile.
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

#[cfg(feature = "scenarios")]
include!(concat!(env!("OUT_DIR"), "/open/lib.rs"));

// The converter is part of the build script, which has no test target of its own.
#[cfg(all(test, not(feature = "scenarios")))]
#[path = "../build/convert.rs"]
mod convert;

#[cfg(all(test, not(feature = "scenarios")))]
#[path = "../build/packages.rs"]
mod packages;
