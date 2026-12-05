//! A pending Soulpit kill on a live owner (#3760 r1 T1): the native stack-40 boss of a Soulpit
//! wave dies and its settlement is queued on the owner's kill queue for the admitted session,
//! the entry the Soulpit lethal callback queues (`record_soulpit_kill`), so the next drain
//! settles it through `settle_soulpit` and its Animus read.
use super::fixture::{debug, id};
use crate::combat::CapturedRewardPrincipal;
use crate::domain::soulpit::BossAbility;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, NodeId,
    RuntimeScopeRefV1, WorldId,
};
use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
use oteryn_gameplay_entities::carrier::soulpit::SoulpitWaveRequest;

/// Kills the stack-40 Soulpit boss of a native wave-4 spawn in its own Instance and queues its
/// settlement on `owner` for the current session of `fence`, attributed to `actor`. Returns the
/// killed boss. The Instance is not the owner's runtime, so the caller must stop before the
/// settlement binds the corpse (it may only drive the queue up to the Animus read).
pub(super) async fn queue_soulpit_boss_kill(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: &CurrentCharacterGameplayFence,
    actor: ExactActorRef,
) -> super::TestResult<ExactActorRef> {
    let world = WorldId::decode(&id(131)).map_err(debug)?;
    let (controller, _) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native.source_digest(),
        [2; 32],
        [3; 32],
        [4; 32],
        (32375, 31151, 8),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        RuntimeScopeRefV1::instance(world, id(132)).map_err(debug)?,
        NodeId::decode(&id(133)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    let actors = {
        let kernel = runtime.borrow_soulpit_kernel().map_err(debug)?;
        kernel
            .carrier
            .spawn_native_soulpit_wave(
                kernel.continuity,
                kernel.content,
                native,
                SoulpitWaveRequest {
                    handoff_id: id(134),
                    wave: 4,
                    species: "oteryn:creature.rat".into(),
                    boss_ability: BossAbility::Overpower,
                    now_micros: 0,
                    positions: std::array::from_fn(|index| {
                        Some(MovementLocalPosition {
                            x: if index == 6 {
                                32376
                            } else {
                                32363 + index as i32
                            },
                            y: if index == 6 { 31144 } else { 31133 },
                            floor: 8,
                        })
                    }),
                },
                |_| true,
            )
            .map_err(debug)?
    };
    let boss = actors[6].ok_or("stack-40 Soulpit boss")?.actor;
    runtime
        // Unsequenced owner occurrences cannot contain the binding's NUL delimiter.
        .commit_monster_lab_damage(boss, b"soulpit-park", i64::MAX)
        .map_err(debug)?;
    let principal = CapturedRewardPrincipal {
        character: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
            .map_err(debug)?,
        lease_generation: fence.character_lease_generation,
        session: fence.game_session_id,
        actor,
    };
    let attack = owner.states.attack.lock().await;
    record_creature_kill(
        &mut runtime,
        KillSink {
            prey: None,
            activity: &[],
            queue: attack.kills(),
            rewards: native.reward_table(),
            charms: None,
        },
        boss,
        principal,
        1000,
        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1_000_000)),
    );
    if !attack.kills().has_session(fence.game_session_id) {
        return Err("the Soulpit boss death was not queued".into());
    }
    Ok(boss)
}
