//! Personal boss defeat domain revisions trigger the screenshot preference.
pub fn advanced(current: u64, previous: u64) -> bool {
    current > previous
}

pub fn defeat_text(creature_key: &str) -> String {
    let mut name = crate::prey::creature_label(creature_key);
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    lfmt!("You defeated {}.", name)
}

#[cfg(test)]
#[test]
fn observations() {
    assert!(advanced(3, 2));
    assert!(!advanced(3, 3));
}
