//! Negotiated command 388 General Stats suffix, after the optional vocation byte.
use oteryn_client_runtime::cyclopedia_character::MovementSpeed;

pub(crate) fn decode_suffix(bytes: &[u8], selected: bool) -> Option<Option<MovementSpeed>> {
    if selected {
        MovementSpeed::decode_suffix(bytes).ok()
    } else {
        bytes.is_empty().then_some(None)
    }
}

#[cfg(test)]
#[test]
fn gap_0603_accepts_only_the_selected_suffix_layout() {
    assert_eq!(decode_suffix(&[], false), Some(None));
    assert_eq!(decode_suffix(&[0], false), None);
    assert_eq!(decode_suffix(&[], true), None);
    assert_eq!(decode_suffix(&[0], true), Some(None));
    assert_eq!(
        decode_suffix(&[1, 54, 1, 220, 0], true),
        Some(Some(MovementSpeed {
            current: 310,
            base: 220
        }))
    );
    assert_eq!(decode_suffix(&[1, 0, 0, 220, 0], true), None);
}
