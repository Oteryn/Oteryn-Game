//! Brainstealer admission, phase progression and the durable NPC hand-in.
use super::classic_quests_fixtures::{install_positions, progress, talk, travel};
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, MovementLocalPosition, OwnerDamageCommand,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::{
    encounter_phases,
    kill_reward::{DrainOutcome, KillSink, record_creature_kill},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, EncounterPhase, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) const NAME: &str = "brainstealer-lever";
const GNOMEVISOR: Position = Position {
    x: 32660,
    y: 31826,
    floor: -10,
};
const START: Position = Position {
    y: GNOMEVISOR.y + 1,
    ..GNOMEVISOR
};
const RESEARCH: &str = "oteryn:quest-progress/too-hot/stage";
const SHIELD: &str = "oteryn:quest-progress/too-hot/crystal-shield";
const CLEAR: &str = "oteryn:quest-progress/too-hot/brainstealer-clear";

#[test]
fn too_hot_finale_shield_gate_two_ward_waves_and_unique_casket() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        super::quest_world_callbacks_fixtures::scenario(NAME, START, false)
    })
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    let start = TilePos {
        x: START.x,
        y: START.y,
        floor: START.floor,
    };
    super::source_world_crop::compile_regions(
        TilePos {
            x: 32053,
            y: 31117,
            floor: -15,
        },
        TilePos {
            x: 32661,
            y: START.y,
            floor: -10,
        },
        start,
        native,
        |diagnostic| {
            matches!(
                (diagnostic.x, diagnostic.y, diagnostic.floor),
                (32054, 31461, -15) | (32529, 31122, -15) | (32660, 31826, -10)
            )
        },
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    callback: &Callback,
) -> TestResult {
    let layout = callback
        .effects
        .encounter
        .as_ref()
        .ok_or("Brainstealer layout")?;
    let Some(EncounterPhase::WardWaves(waves)) = &layout.phase else {
        return Err("Brainstealer wave binding".into());
    };
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native profiles")?;
    let actor = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }

    let portal = super::quest_world_callbacks_fixtures::callback("brainstealer-access")?;
    let source = portal.selector.position.ok_or("entrance tile")?;
    let approach = Position {
        x: source.x - 1,
        y: source.y + 1,
        ..source
    };
    let [contact] =
        install_positions(owner, admitted, ["oteryn:npc.gnomevisor"], [GNOMEVISOR]).await?;
    travel(owner, admitted, approach).await?;
    let _ = owner
        .paced_step(
            actor,
            session,
            oteryn_protocol_oteryn::world_spatial::StepDirection::NorthEast,
        )
        .await;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(approach)
    );

    travel(owner, admitted, START).await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(RESEARCH.into(), 3)],
        0xb9,
    )
    .await?;
    owner.refresh_quest_session(session, false).await;
    talk(owner, admitted, contact, 701, "hi").await?;
    talk(owner, admitted, contact, 702, "expecting").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, contact, 703, "doing").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);

    travel(owner, admitted, approach).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let _ = owner
        .paced_step(
            actor,
            session,
            oteryn_protocol_oteryn::world_spatial::StepDirection::NorthEast,
        )
        .await;
    let arrival = portal.teleport.ok_or("entrance destination")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(arrival)
    );
    let station = layout.players.first().ok_or("first station")?;
    travel(owner, admitted, station.from).await?;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    assert_eq!(
        super::too_hot_research_fixtures::use_object(owner, admitted, callback, 0).await?,
        UseDisposition::Committed
    );

    let observed = owner.owner_now();
    let now = observed.get();
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let find = |runtime: &crate::foundation::ChannelRuntimeV1,
                creature: &str,
                at: MovementLocalPosition|
     -> TestResult<ExactActorRef> {
        runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .find_map(|(who, pos, _)| {
                (pos.position() == at
                    && runtime.matches_live_creature_identity(who, creature.as_bytes()))
                .then_some(who)
            })
            .ok_or_else(|| format!("missing {creature} at {at:?}").into())
    };
    let boss_spawn = layout.monsters.first().ok_or("boss spawn")?;
    let boss = find(
        &runtime,
        &boss_spawn.creature,
        super::quest_world_callbacks_fixtures::local(boss_spawn.position),
    )?;
    let (_, maximum, _) = runtime.encounter_health_and_hits(boss).map_err(debug)?;
    let mut sequence = 800;
    let mut damage =
        |runtime: &mut crate::foundation::ChannelRuntimeV1, target, creature: &str, amount| {
            sequence += 1;
            let command = CommandId::new(sequence).map_err(debug)?;
            runtime
                .borrow_exact_actor_commit_at(now / 1_000)
                .commit_damage_for_bound_attacker(
                    target,
                    actor,
                    CommandRef::new(session, command),
                    0,
                    OwnerDamageCommand {
                        target: creature.as_bytes(),
                        occurrence: &sequence.to_be_bytes(),
                        binding: b"brainstealer-test",
                        damage: amount,
                    },
                )
                .map_err(debug)
        };
    for threshold in &waves.thresholds {
        let floor = maximum * i64::from(*threshold) / 100;
        assert_eq!(
            damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
            floor
        );
        encounter_phases::tick(&mut runtime, &states, now);
        assert_eq!(
            damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
            floor
        );
        for &spawn in &waves.add_spawns {
            let add = find(
                &runtime,
                &waves.add_creature,
                super::quest_world_callbacks_fixtures::local(spawn),
            )?;
            for _ in 0..waves.hits_per_ward {
                damage(&mut runtime, add, &waves.add_creature, 1)?;
            }
        }
        encounter_phases::tick(&mut runtime, &states, now);
    }
    assert_eq!(
        damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
        0
    );
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(debug)?;
    record_creature_kill(
        &mut runtime,
        KillSink {
            prey: Some(&states),
            activity: &[],
            queue: &queue,
            rewards: native.reward_table(),
            charms: None,
        },
        boss,
        crate::combat::CapturedRewardPrincipal {
            character: lease.character_id(),
            lease_generation: lease.generation(),
            session,
            actor,
        },
        now / 1_000,
        Some(observed),
    );
    drop(states);
    drop(runtime);
    assert_eq!(
        Box::pin(owner.drain_kill_rewards(session)).await,
        DrainOutcome::Drained
    );
    assert_eq!(progress(owner, admitted, authority, CLEAR).await?, 1);

    travel(owner, admitted, START).await?;
    talk(owner, admitted, contact, 704, "hi").await?;
    talk(owner, admitted, contact, 705, "doing").await?;
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, contact, 706, "doing").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 7);
    let rewards: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i36836' AND lifecycle=1"
    ).fetch_one(&h.pool).await?;
    assert_eq!(rewards, 1);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/some_like_it_hot'"
    ).fetch_one(&h.pool).await?;
    assert_eq!(achievements, 1);
    Ok(())
}
