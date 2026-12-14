use super::*;
#[test]
fn house_transfer_batches_are_bounded_sorted_and_have_exact_subjects() {
    let id = |n| {
        let mut id = [0; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id[15] = n;
        id
    };
    let batch: Vec<_> = (1..=100).map(|n| (id(n), id(n % 2 + 1))).collect();
    assert!(valid_step(&batch));
    let mut too_many = batch.clone();
    too_many.push((id(101), id(1)));
    assert!(!valid_step(&too_many));
    let mut duplicate = batch.clone();
    duplicate[1] = duplicate[0];
    assert!(!valid_step(&duplicate));
    let mut unordered = batch.clone();
    unordered.swap(0, 1);
    assert!(!valid_step(&unordered));
    assert!(!valid_step(&[(id(1), [0; 16])]));
    assert!(valid_step(&[]));
}

#[test]
fn transfer_requires_both_uuid_tags_on_each_identity() {
    let uuid = |version, variant| {
        let mut value = [1; 16];
        value[6] = version;
        value[8] = variant;
        value
    };
    let valid = uuid(0x75, 0x9f);
    for version in [0x45, 0x75, 0x85] {
        for variant in [0x1f, 0x5f, 0x9f, 0xdf] {
            let candidate = uuid(version, variant);
            let expected = version == 0x75 && variant == 0x9f;
            assert_eq!(valid_step(&[(candidate, valid)]), expected);
            assert_eq!(valid_step(&[(valid, candidate)]), expected);
        }
    }
}
