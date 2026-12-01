use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_entities::ChannelRuntimeV1;

pub fn publish_native_facing(
    runtime: &mut ChannelRuntimeV1,
    table: &crate::ai_think::CreatureAiTable,
    actor: crate::foundation::ExactActorRef,
) {
    let Some(state) = table.state(actor) else {
        return;
    };
    if !state.profile().is_native() {
        return;
    }
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return;
    };
    let facing = match state.attack_facing() {
        crate::movement::CardinalStep::North => crate::foundation::MovementFacing::North,
        crate::movement::CardinalStep::East => crate::foundation::MovementFacing::East,
        crate::movement::CardinalStep::South => crate::foundation::MovementFacing::South,
        crate::movement::CardinalStep::West => crate::foundation::MovementFacing::West,
        crate::movement::CardinalStep::NorthEast | crate::movement::CardinalStep::NorthWest => {
            crate::foundation::MovementFacing::North
        }
        crate::movement::CardinalStep::SouthEast | crate::movement::CardinalStep::SouthWest => {
            crate::foundation::MovementFacing::South
        }
    };
    if expected.facing() == Some(facing) {
        return;
    }
    // Publish the source AI turn through the same pose owner as ordinary turns.
    // This neither moves the actor nor changes its last translation revision.
    let _ = runtime
        .borrow_movement_position()
        .commit_turn(expected, facing);
}

// Source overlays admit only callbacks bound to the exact live creature and
// current native content; Soul War's overlay additionally requires an Instance.
pub fn accepts_source_overlay(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: crate::foundation::ExactActorRef,
    ability: &crate::content::ProjectV2DefinitionRef,
) -> bool {
    if native.source_digest() != runtime.content_pin().server_artifact_digest() {
        return false;
    }
    let Ok(key) = runtime.current_live_creature_identity(actor) else {
        return false;
    };
    let mut records = native
        .creature_profiles()
        .records
        .iter()
        .filter(|record| record.profile.target.key.as_bytes() == key);
    let Some(record) = records.next() else {
        return false;
    };
    records.next().is_none()
        && (native
            .omrafir_source_attacks(&record.profile.target)
            .is_some_and(|source| source.accepts_ability(ability))
            || (matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ) && native
                .soul_war_source_attacks(&record.profile.target)
                .is_some_and(|source| source.accepts_ability(ability))))
}
