use oteryn_gameplay_characters::character_authority_audit::{
    CharacterAuthorityBootstrappedV1, CharacterAuthorityTransitionV1, CharacterLifecycleV1,
    encode_bootstrap,
};
use prost::Message as _;

#[test]
fn bootstrap_audit_payload_identifies_the_initial_active_character()
-> Result<(), prost::DecodeError> {
    let (account, character, world) = ([1; 16], [2; 16], [3; 16]);
    let payload = encode_bootstrap(&account, &character, &world);
    let event = CharacterAuthorityBootstrappedV1::decode(payload.as_slice())?;

    assert_eq!(event.account_id, account);
    assert_eq!(event.character_id, character);
    assert_eq!(event.world_id, world);
    assert_eq!(event.lifecycle(), CharacterLifecycleV1::Active);
    assert_eq!(event.character_revision, 1);
    assert_eq!(
        event.transition(),
        CharacterAuthorityTransitionV1::InitialBootstrapCreate,
    );
    Ok(())
}
