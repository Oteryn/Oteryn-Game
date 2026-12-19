use oteryn_client_runtime::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_V1;
use oteryn_client_runtime::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_session::CLIENT_SUPPORTED_CAPABILITIES;

#[test]
fn native_client_advertises_difficulty_with_its_boss_encounter_prerequisite() {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_BOSS_ENCOUNTER_V1));
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_BOSS_DIFFICULTY_V1));
}
