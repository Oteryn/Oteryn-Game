//! Independent eligibility lists for native callback and death-event captures.
use oteryn_gameplay_domain::domain::const_json::ConstJson;

pub(super) const fn read<const N: usize>(document: &'static str) -> [&'static str; N] {
    let mut reader = ConstJson::new(document);
    reader.token(b'[');
    let mut keys = [""; N];
    let mut i = 0;
    while i < N {
        reader.element(i);
        let key = reader.nonempty_text();
        let mut j = 0;
        while j < i {
            assert!(!same_key(keys[j], key), "duplicate native creature key");
            j += 1;
        }
        keys[i] = key;
        i += 1;
    }
    reader.token(b']');
    reader.finish();
    keys
}

const fn same_key(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len() {
        if left.as_bytes()[i] != right.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}
