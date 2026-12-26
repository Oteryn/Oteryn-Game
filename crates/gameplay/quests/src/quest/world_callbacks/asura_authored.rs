//! Exact owner-authored Asura callbacks; no donor implementation is claimed.
use super::Callback;

pub(super) fn admitted(callback: &Callback) -> bool {
    if !callback.key.starts_with(super::witness::ASURA_PREFIX)
        || !callback
            .sources
            .iter()
            .any(|s| s == "authored per owner rule")
    {
        return false;
    }
    super::witness::ASURA.get(&callback.key) == Some(callback)
}

#[cfg(test)]
#[path = "asura_authored_tests.rs"]
mod tests;
