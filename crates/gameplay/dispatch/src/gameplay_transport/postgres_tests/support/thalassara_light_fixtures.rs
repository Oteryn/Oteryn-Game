use super::classic_quests_fixtures::travel;
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::shards_research_fixtures::enable_native_views;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, OwnerDamageCommand};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::carrier::thalassara_fanatic::{ELITE_FANATIC, PETRIFIED_FANATIC};
use oteryn_gameplay_quests::quest::{
    make_believe::{QUEST, THALASSARA},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::creature_push::{
    CAPABILITY_CREATURE_PUSH_V1, COMMAND_TYPE_CREATURE_PUSH_INTENT, CreaturePushDisposition,
    CreaturePushIntent, encode_creature_push_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDisposition, decode_step_result_paced, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

pub(super) const NAME: &str = "make-believe-step-into-light";
pub(super) const START: Position = at(33743, 32687, -15);
const ARRIVAL: Position = at(33998, 32632, -8);
const NORTH_APPROACH: Position = at(33998, 32621, -8);
const NEXT: Position = at(33679, 32752, -15);
const MOVES: [(Position, Position, Position); 8] = [
    (
        at(33996, 32623, -8),
        at(33995, 32623, -8),
        at(33996, 32624, -8),
    ),
    (
        at(34000, 32623, -8),
        at(34001, 32623, -8),
        at(34000, 32624, -8),
    ),
    (
        at(33996, 32627, -8),
        at(33995, 32627, -8),
        at(33996, 32626, -8),
    ),
    (
        at(34000, 32627, -8),
        at(34001, 32627, -8),
        at(34000, 32626, -8),
    ),
    (
        at(33996, 32631, -8),
        at(33995, 32631, -8),
        at(33996, 32630, -8),
    ),
    (
        at(34000, 32631, -8),
        at(34001, 32631, -8),
        at(34000, 32630, -8),
    ),
    (
        at(33997, 32626, -8),
        at(33997, 32625, -8),
        at(33998, 32626, -8),
    ),
    (
        at(33999, 32628, -8),
        at(33999, 32629, -8),
        at(33998, 32628, -8),
    ),
];

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, START, &[ARRIVAL, NORTH_APPROACH, NEXT])
}

async fn assert_where(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    expected: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    Ok(())
}

async fn hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    player: ExactActorRef,
    defender: ExactActorRef,
    command: u64,
) -> TestResult {
    let result = owner
        .runtime
        .lock()
        .await
        .borrow_exact_actor_commit_at(owner.owner_now().get() / 1_000)
        .commit_swing_damage_for_bound_attacker(
            defender,
            player,
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            1,
            OwnerDamageCommand {
                target: ELITE_FANATIC.as_bytes(),
                occurrence: admitted.game_session_id.as_bytes(),
                binding: b"thalassara-guardian-petrification",
                damage: 30_000,
            },
        )
        .map_err(debug)?;
    assert!(result.applied);
    assert_eq!((result.health_before, result.health_after), (6000, 2000));
    Ok(())
}

async fn attempt_gate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<StepDisposition> {
    travel(owner, admitted, NORTH_APPROACH).await?;
    step_north(owner, admitted).await
}

async fn step_north(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<StepDisposition> {
    owner.clock_origin = owner.clock_origin.checked_sub(Duration::from_secs(2)).ok_or("movement clock")?;
    let command = admitted.continuity.next_command_id;
    let result = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    decode_step_result_paced(&result, true).map_err(debug)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let mut caps = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    caps.extend([CAPABILITY_PACED_MOVEMENT_V1, CAPABILITY_CREATURE_PUSH_V1]);
    caps.sort_unstable();
    caps.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &caps)
            .ok_or("native statue push capability")?;
    assert!(admitted.continuity.selected_capabilities.command_selected(COMMAND_TYPE_CREATURE_PUSH_INTENT));
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("Make Believe definition")?;
    seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(super::recifar_fixtures::STORY.into(), 3), (THALASSARA.into(), 9)],
        178,
    ).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let player = admitted.runtime_actor.ok_or("Thalassara adventurer")?;
    assert_eq!(step_north(owner, admitted).await?, StepDisposition::Moved);
    assert_where(owner, player, ARRIVAL).await?;
    assert_eq!(gate_appearance(owner)?, 39238);
    assert!(!seal_removed(owner)?);
    assert_eq!(
        attempt_gate(owner, admitted).await?,
        StepDisposition::Blocked
    );
    let defenders = {
        let runtime = owner.runtime.lock().await;
        runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .filter(|(actor, _, _)| {
                runtime.matches_live_creature_identity(*actor, ELITE_FANATIC.as_bytes())
            })
            .map(|(actor, position, _)| (position.position(), actor))
            .collect::<Vec<_>>()
    };
    assert_eq!(defenders.len(), MOVES.len());
    let first = defenders
        .iter()
        .find(|(position, _)| *position == local(MOVES[0].0))
        .map(|(_, actor)| *actor)
        .ok_or("first elite fanatic")?;
    hit(owner, admitted, player, first, 3530).await?;
    advance(owner, Duration::from_millis(250)).await?;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(first, PETRIFIED_FANATIC.as_bytes())
    );
    advance(owner, Duration::from_secs(40)).await?;
    assert_eq!(
        owner.runtime.lock().await.live_creature_health(first),
        Some(6000)
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(first, ELITE_FANATIC.as_bytes())
    );
    for (index, (spawn, pad, approach)) in MOVES.into_iter().enumerate() {
        let defender = defenders
            .iter()
            .find(|(position, _)| *position == local(spawn))
            .map(|(_, actor)| *actor)
            .ok_or("guardian at the actual admitted cell")?;
        hit(
            owner,
            admitted,
            player,
            defender,
            3531 + u64::try_from(index)?,
        )
        .await?;
        advance(owner, Duration::from_millis(250)).await?;
        travel(owner, admitted, approach).await?;
        let payload = {
            let runtime = owner.runtime.lock().await;
            let target = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|entry| entry.actor == defender)
                .ok_or("native statue")?;
            assert!(runtime.matches_live_creature_identity(defender, PETRIFIED_FANATIC.as_bytes()));
            assert_eq!(
                runtime
                    .companion_snapshot(defender)
                    .map_err(debug)?
                    .state
                    .object_look_type,
                Some(54475)
            );
            let destination = owner
                .wire_position_frame(&runtime)
                .and_then(|frame| frame.project(local(pad)))
                .ok_or("statue native pad")?;
            encode_creature_push_intent(&CreaturePushIntent {
                target: EntityRef {
                    identity: defender.placement_identity(),
                    generation: target.generation,
                },
                destination,
            })
            .map_err(debug)?
        };
        if index == MOVES.len() - 1 {
            assert_eq!(
                attempt_gate(owner, admitted).await?,
                StepDisposition::Blocked
            );
            travel(owner, admitted, approach).await?;
        }
        let command = admitted.continuity.next_command_id;
        let result = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_CREATURE_PUSH_INTENT,
            payload,
        )
        .await?;
        assert_eq!(result, [8, CreaturePushDisposition::Moved as u8]);
        assert_where(owner, defender, pad).await?;
    }
    advance(owner, Duration::from_millis(250)).await?;
    assert_eq!(gate_appearance(owner)?, 37000);
    assert!(seal_removed(owner)?);
    assert_eq!(attempt_gate(owner, admitted).await?, StepDisposition::Moved);
    assert_where(owner, player, NEXT).await?;
    let step: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(THALASSARA)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(step, 10);
    let journal = super::quest_world_callbacks_fixtures::native_journal_description_and_resume(
        owner, admitted, "Make Believe", "Step into the Light", true,
    ).await?;
    assert!(journal.contains("opened the way to Phosphorus"), "{journal}");
    advance(owner, Duration::from_secs(20 * 60)).await?;
    assert_eq!(gate_appearance(owner)?, 39238);
    assert!(!seal_removed(owner)?);
    Ok(())
}

async fn advance(owner: &mut ComposedFreshAdmission<'_, '_, '_>, duration: Duration) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(duration)
        .ok_or("Thalassara timer clock")?;
    owner.drain_quest_encounter_deadlines().await;
    Ok(())
}


fn gate_appearance(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<u16> {
    use crate::map::view::MapFacts;
    let map = owner.bundle_map().ok_or("Thalassara World")?;
    let at = crate::map::overlay::TilePos { x: 33998, y: 32620, floor: -8 };
    let id = map.overlay.base().tile(at.x, at.y, at.floor)
        .and_then(|tile| tile.ids().get(2).copied())
        .ok_or("Thalassara gate placement")?;
    Ok(map.facts.base_entry(at, 2, id).ok_or("Thalassara gate state")?.appearance_id)
}

fn seal_removed(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<bool> {
    use crate::map::view::{MapFacts, placement_key};
    let map = owner.bundle_map().ok_or("Thalassara World")?;
    let at = crate::map::overlay::TilePos { x: 33998, y: 32620, floor: -8 };
    let seal = placement_key(at, 3).ok_or("native sealed passage")?;
    Ok(map.facts.base_hidden(seal))
}
