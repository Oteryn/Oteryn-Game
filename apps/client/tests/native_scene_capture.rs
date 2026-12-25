//! Run the server captures before replaying this target. Use the same output paths for both runs.
//! - Q04_EMPTY_OUTFIT_CAPTURE_PATH: q04_empty_outfit_staff_hide_and_restore_on_postgres
//! - Q04_NATIVE_OBJECT_CAPTURE_PATH: q04_native_object_appearance_changes_and_retires_on_postgres
//! - Q04_NATIVE_CUE_CAPTURE_PATH: q04_native_cue_follows_committed_primal_entry_on_postgres
//!
//! Set OTERYN_ASSET_DIR to the checkout root for the pinned native sprite assets.

#[path = "../src/play/capture_test_support.rs"]
mod capture_test_support;

#[path = "../src/features/0006-world-spatial-entities/tests/empty_outfit_journey.rs"]
mod empty_outfit_journey;

#[path = "../src/features/0023-presentation/tests/native_cue_reentry.rs"]
mod native_cue_reentry;

#[path = "../src/features/0006-world-spatial-entities/tests/native_object_journey.rs"]
mod native_object_journey;
