use super::classic_quests_fixtures::travel;
use super::fixture::{Harness, debug, id};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume};
use super::questpc7_native_deaths_fixtures::lethal_creature;
use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
use super::shards_research_fixtures::enable_native_views;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{
    CarrierError, CommandId, CommandRef, ExactActorRef, NativeSummonAdmissionSpec,
    OwnerDamageCommand,
};
use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::make_believe::{MAIOR, MAIOR_GUARDIAN, QUEST, THALASSARA};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Duration;

pub(super) const NAME: &str = "authored-make-believe-maior-domus";
pub(super) const START: Position = at(33681, 32685);
const LEVER: Position = at(33679, 32686);
const FIRST_STAND: Position = at(33679, 32687);
const SECOND_STAND: Position = at(33679, 32688);
const GUARDIAN: Position = at(33744, 32690);
const PAD: [[Position; 2]; 3] = [
    [at(33735, 32690), at(33736, 32690)],
    [at(33751, 32690), at(33752, 32690)],
    [at(33743, 32696), at(33744, 32696)],
];

const fn at(x: u16, y: u16) -> Position {
    Position { x, y, floor: -15 }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[FIRST_STAND, PAD[0][0], PAD[1][0], PAD[2][0]],
    )
}

pub(super) async fn peer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    leader: &AdmittedSession,
) -> TestResult<AdmittedSession> {
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player_from_source_owned,
    };
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let (current, operation) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        now,
        Some("platform-test"),
    )
    .await
    .map_err(|error| format!("Maior peer Fresh admission: {error}"))?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("Maior peer fence")?;
    let actor = {
        let _permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("Maior source lane")?;
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(fence.game_session_id)
            .map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    let mut continuity = SessionContinuity::FRESH;
    continuity.selected_capabilities = leader.continuity.selected_capabilities;
    let mut admitted = AdmittedSession {
        game_session_id: fence.game_session_id,
        world_id: leader.world_id,
        channel_id: leader.channel_id,
        runtime_actor: Some(actor),
        first_entry: crate::gameplay_transport::connection::FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("Maior peer transport")?,
            account_id: id(63),
        }),
        continuity,
        item_fence: Some(fence),
    };
    super::srx3_activity_source_fixture::prepare_player_with_operation(
        h,
        owner,
        &mut admitted,
        350,
        "sorcerer",
        &operation,
    )
    .await
    .map_err(|error| format!("Maior peer vocation and level: {error}"))?;
    Ok(admitted)
}

async fn guardians(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    boss: ExactActorRef,
    commands: std::ops::Range<u64>,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native guardian definitions")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let actor = admitted.runtime_actor.ok_or("guardian attacker")?;
    for command in commands {
        let observed = owner.owner_now();
        let now = observed.get() / 1000;
        let mut runtime = owner.runtime.lock().await;
        let (scope, generation) = runtime.encounter_owner_scope();
        let mut scope = crate::foundation::scoped_fence_fixture(scope, generation);
        let input = scope.accept_input(generation).map_err(debug)?;
        let spec = NativeSummonAdmissionSpec::qualified(
            MAIOR,
            MAIOR_GUARDIAN,
            runtime
                .companion_policy(MAIOR_GUARDIAN)
                .map_err(debug)?
                .maximum_health,
            0,
            5,
            1,
            runtime.content_pin().server_artifact_digest(),
        )
        .map_err(debug)?;
        let guardian = runtime
            .admit_native_summon(&scope, scope.stamp(input), boss, &spec, local(GUARDIAN))
            .map_err(|error| format!("Maior guardian admission {command}: {error:?}"))?;
        runtime
            .install_creature_policy(guardian, MAIOR_GUARDIAN)
            .map_err(|error| format!("Maior guardian policy {command}: {error:?}"))?;
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(debug)?;
        let health = i64::try_from(runtime.live_creature_health(guardian).ok_or("live guardian")?)?;
        let outcome = runtime
            .borrow_exact_actor_commit_at(now)
            .commit_swing_damage_for_bound_attacker(
                guardian,
                actor,
                CommandRef::new(admitted.game_session_id, CommandId::new(command).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: MAIOR_GUARDIAN.as_bytes(),
                    occurrence: admitted.game_session_id.as_bytes(),
                    binding: b"maior-domus-native-guardian",
                    damage: health,
                },
            )
            .map_err(|error| format!("Maior guardian defeat {command}: {error:?}"))?;
        assert_eq!(outcome.health_after, 0, "one native guardian defeat");
        let states = owner.states.spell_states.lock().await;
        for _ in 0..2 {
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: Some(&states),
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                guardian,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session: admitted.game_session_id,
                    actor,
                },
                now,
                Some(observed),
            );
        }
    }
    Ok(())
}

fn damage(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    target: ExactActorRef,
    attacker: &AdmittedSession,
    now: u64,
    command: u64,
    health: i64,
) -> Result<(), CarrierError> {
    let actor = attacker.runtime_actor.ok_or(CarrierError::PlanConflict)?;
    let command_id = CommandId::new(command).map_err(|_| CarrierError::PlanConflict)?;
    runtime
        .borrow_exact_actor_commit_at(now)
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(attacker.game_session_id, command_id),
            1,
            OwnerDamageCommand {
                target: MAIOR.as_bytes(),
                occurrence: attacker.game_session_id.as_bytes(),
                binding: b"maior-domus-native-journey",
                damage: health,
            },
        )
        .map(|_| ())
}

async fn tick(owner: &mut ComposedFreshAdmission<'_, '_, '_>, turns: usize) -> TestResult {
    for _ in 0..turns {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("energy turn clock")?;
        owner.drain_quest_encounter_deadlines().await;
    }
    Ok(())
}

async fn shielded(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: &AdmittedSession,
    boss: ExactActorRef,
    command: u64,
) {
    assert_eq!(
        damage(
            &mut *owner.runtime.lock().await,
            boss,
            leader,
            owner.owner_now().get() / 1_000,
            command,
            100
        ),
        Err(CarrierError::PlanConflict)
    );
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, leader)?;
    let _source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::srx3_activity_source_fixture::prepare_player_vocation(h, owner, leader, 350, "knight")
        .await
        .map_err(|error| format!("Maior leader vocation and level: {error}"))?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, leader).await?;
    let peer = peer(owner, h, leader).await?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|c| c.definition_hash(QUEST))
        .ok_or("Maior Domus quest pin")?;
    let prior = [(super::recifar_fixtures::STORY.into(), 3), (THALASSARA.into(), 8)];
    seed_quest_prerequisites(h, owner, leader, &prior, 129).await?;
    seed_quest_prerequisites(h, owner, &peer, &prior, 130).await?;
    for player in [&*leader, &peer] {
        let character = player.item_fence.ok_or("sanctum item fence")?.character_id;
        let actor = player.runtime_actor.ok_or("sanctum member")?;
        super::qc_pinned_world::seed_unfinished_state_for(
            h,
            *character.as_bytes(),
            QUEST,
            &oteryn_world_bundle::npc::hex(&pin),
        )
        .await?;
        owner
            .refresh_quest_session(player.game_session_id, true)
            .await;
        assert!(
            owner
                .refresh_source_party_presence(
                    actor,
                    player.game_session_id
                )
                .await
        );
    }
    travel(owner, leader, FIRST_STAND).await?;
    travel(owner, &peer, SECOND_STAND).await?;
    let callback = owner.callback_content().iter()
        .find(|callback| callback.key == oteryn_gameplay_quests::quest::make_believe::MAIOR_FIGHT)
        .ok_or("published Maior lever")?;
    assert!(oteryn_gameplay_quests::quest::make_believe::maior_encounter(callback));
    {
        use crate::spell::Vocation;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        runtime.companion_policy(MAIOR).map_err(debug)?;
        let sessions = owner.states.quest_sessions.lock().map_err(|_| "Maior quest sessions")?;
        for (player, stand, vocation) in [
            (&*leader, FIRST_STAND, Vocation::Knight),
            (&peer, SECOND_STAND, Vocation::Sorcerer),
        ] {
            let actor = player.runtime_actor.ok_or("sanctum member")?;
            let session = player.game_session_id;
            assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), local(stand));
            runtime.bound_attacker_lease(actor, session).map_err(debug)?;
            let state = states.get(&runtime, actor, session).ok_or("sanctum member's cast state")?;
            assert_eq!(state.character_facts().level, 350);
            assert_eq!(state.character_facts().vocation, vocation);
            assert!(states.spell_idle(&runtime, actor, session));
            assert_eq!(sessions.get(&session).and_then(|entry| entry.copy.as_ref())
                .and_then(|copy| copy.tracks().get(THALASSARA)), Some(&8));
        }
    }
    let switch = object_target(
        owner,
        TilePos {
            x: LEVER.x,
            y: LEVER.y,
            floor: LEVER.floor,
        },
        2,
    )?;
    let command = leader.continuity.next_command_id;
    let latched = "SELECT count(*) FROM game_premium_activation_latch";
    let before: i64 = sqlx::query_scalar(latched).fetch_one(&h.pool).await?;
    assert_eq!(before, 0, "the lever is the first Premium reader of this node");
    assert_eq!(
        use_target(owner, leader, command, &switch).await?,
        UseDisposition::Committed
    );
    let after: i64 = sqlx::query_scalar(latched).fetch_one(&h.pool).await?;
    assert_eq!(after, 1, "the lever settled Premium delivery before its write");
    let boss = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|entry| runtime.matches_live_creature_identity(entry.actor, MAIOR.as_bytes()))
            .ok_or("admitted Maior Domus")?
            .actor
    };
    shielded(owner, leader, boss, 90_000).await;
    guardians(owner, leader, boss, 90_001..90_020).await?;
    guardians(owner, &peer, boss, 90_020..90_050).await?;
    travel(owner, leader, PAD[0][0]).await?;
    travel(owner, &peer, PAD[0][1]).await?;
    tick(owner, 1).await?;
    shielded(owner, leader, boss, 90_051).await;

    guardians(owner, leader, boss, 90_052..90_053).await?;
    travel(owner, &peer, at(33738, 32692)).await?;
    tick(owner, 1).await?;
    shielded(owner, leader, boss, 90_053).await;
    for (i, pad) in PAD.iter().enumerate() {
        let command = 90_060 + 3 * u64::try_from(i)?;
        travel(owner, leader, pad[0]).await?;
        travel(owner, &peer, pad[1]).await?;
        tick(owner, 1).await?;
        damage(
            &mut *owner.runtime.lock().await,
            boss,
            leader,
            owner.owner_now().get() / 1_000,
            command,
            1,
        )
        .map_err(|error| format!("Maior must be vulnerable on energy floor {i}: {error:?}"))?;
        tick(owner, 7).await?;
        damage(
            &mut *owner.runtime.lock().await,
            boss,
            leader,
            owner.owner_now().get() / 1_000,
            command + 1,
            1,
        )
        .map_err(|error| format!("Maior energy floor {i} must still be active: {error:?}"))?;
        tick(owner, 1).await?;
        shielded(owner, leader, boss, command + 2).await;
    }
    travel(owner, leader, PAD[0][0]).await?;
    travel(owner, &peer, PAD[0][1]).await?;
    tick(owner, 1).await?;
    shielded(owner, leader, boss, 90_074).await;
    guardians(owner, leader, boss, 90_075..90_095).await?;
    guardians(owner, &peer, boss, 90_095..90_125).await?;
    tick(owner, 1).await?;
    lethal_creature(owner, leader, boss, 90_125, MAIOR).await?;
    let finished: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid",
    ).bind(THALASSARA).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(finished, 9);
    let shown = native_journal_description_and_resume(
        owner,
        leader,
        "Make Believe",
        "Breach the Inner Sanctum",
        true,
    )
    .await?;
    assert!(shown.contains("Maior Domus fell"), "{shown}");
    Ok(())
}
