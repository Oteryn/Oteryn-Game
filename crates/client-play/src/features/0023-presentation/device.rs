//! Shared exact device selection used by the native output builder.
pub fn select_audio_device(requested: &str, names: &[String]) -> Result<Option<usize>, String> {
    if requested.is_empty() {
        return Ok(None);
    }
    names
        .iter()
        .position(|name| name == requested)
        .map(Some)
        .ok_or_else(|| format!("Audio output device is unavailable: {requested}"))
}

/// Names in device order. A device that cannot tell its name keeps its place with an empty
/// name, which no request matches, so it does not block the other devices.
#[cfg(any(bevy_shell, test, feature = "test-support"))]
pub(super) fn device_names<E>(names: impl Iterator<Item = Result<String, E>>) -> Vec<String> {
    names.map(Result::unwrap_or_default).collect()
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn a_nameless_device_does_not_block_or_shift_the_others() {
        let names = device_names([Err("gone"), Ok("Speakers".to_owned())].into_iter());
        assert_eq!(select_audio_device("Speakers", &names), Ok(Some(1)));
        assert_eq!(select_audio_device("", &names), Ok(None));
        assert!(select_audio_device("Headset", &names).is_err());
    }
}
