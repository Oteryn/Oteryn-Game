//! Historic source-only conversations require their explicit native caller.
use super::ordinary::{self, Role};

pub(super) fn allows(key: &str, native_quest: bool) -> bool {
    native_quest || !ordinary::has(key, Role::NativeCallerOnly)
}
