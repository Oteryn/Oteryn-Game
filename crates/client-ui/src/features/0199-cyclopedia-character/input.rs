use oteryn_input_actions::NormalizedInputEvent;
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0199-cyclopedia-character-open", events)
}

/// Empty selects self; otherwise use the native contract's 16-byte Character id.
pub fn set_target(p: &mut super::CyclopediaCharacterPanel, text: &str) -> bool {
    if p.request_pending() {
        return false;
    }
    let text = text.trim();
    let target = if text.is_empty() {
        None
    } else {
        if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let mut id = [0; 16];
        for (i, byte) in id.iter_mut().enumerate() {
            let Ok(value) = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16) else {
                return false;
            };
            *byte = value;
        }
        Some(id)
    };
    p.change_target(target);
    p.offset = 0;
    p.result = None;
    p.feedback = None;
    true
}

pub fn blessings_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0199-blessings-open", events)
}
