use super::*;
#[test]
fn guild_chat_requires_chat_and_resume_cannot_drop_or_widen_it() {
    let unsupported =
        SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[36]).expect("bounded");
    assert!(unsupported.to_vec().is_empty());
    let guild =
        SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[7, 36]).expect("bounded");
    assert_eq!(guild.to_vec(), [7, 36]);
    assert!(guild.resumable_with(&[7, 36, 1000]));
    assert!(!guild.resumable_with(&[7]));
    let old = SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[7]).expect("bounded");
    assert!(old.resumable_with(&[7, 36]));
    assert_eq!(old.to_vec(), [7]);
}

#[test]
fn private_channels_require_chat_and_resume_cannot_drop_them() {
    let unsupported =
        SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[80]).expect("bounded");
    assert!(unsupported.to_vec().is_empty());
    let channels =
        SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[7, 80]).expect("bounded");
    assert_eq!(channels.to_vec(), [7, 80]);
    assert!(!channels.resumable_with(&[7]));
}
