#[path = "f_w04_query/f_w04_parity.rs"]
mod f_w04_parity;

use super::cyclopedia_fixtures::support;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, fresh_capability_selection};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::raid_schedule::{
    CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY, RaidScheduleState,
    decode_raid_schedule_state,
};
use std::time::Duration;

#[test]
fn malformed_raid_query_is_rejected_without_changing_the_durable_projection() -> TestResult {
    query_refusal(
        "malformed_raid_query_is_rejected_without_changing_the_durable_projection",
        &[0],
        true,
    )
}

#[test]
fn raid_query_requires_the_negotiated_capability() -> TestResult {
    query_refusal("raid_query_requires_the_negotiated_capability", &[], false)
}

fn query_refusal(name: &'static str, payload: &'static [u8], negotiated: bool) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    };
    scenario_thread::run(name, move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let tag = if negotiated {
                "f_w04_malformed"
            } else {
                "f_w04_capability"
            };
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result: TestResult = async {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut deps = Dependencies::new()?;
                let world =
                    crate::map::spell_tiles::tests::movement_arena::rectangle((0, 0), (31, 31), -7);
                let cells = world
                    .movement_cells(deps.room.movement_cells())
                    .map_err(debug)?;
                let mut admitted = deps.admitted;
                let pin = ChannelContentPin::from_activation(
                    admitted.world_id,
                    1,
                    [1; 32],
                    [2; 32],
                    world.frame_binding_digest(admitted.world_id),
                    world.map_revision_digest(),
                    (1, 0, 7),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    admitted.world_id,
                    admitted.channel_id,
                    NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    2,
                    pin,
                )
                .map_err(debug)?;
                let reserved = runtime
                    .reserve_fresh_session(admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                admitted.runtime_actor = Some(deps.actor);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let mut owner = deps.owner(&h, &authority);
                owner.movement_cells = (&cells).into();
                deps.initialize(&owner).await;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                let selected =
                    fresh_capability_selection(&owner, &[6, CAPABILITY_RAID_SCHEDULE_V1])
                        .await
                        .ok_or("raid schedule capability selection")?;
                assert!(selected.contains(CAPABILITY_RAID_SCHEDULE_V1));
                admitted.continuity.selected_capabilities = if negotiated {
                    selected
                } else {
                    fresh_capability_selection(&owner, &[6])
                        .await
                        .ok_or("legacy capability selection")?
                };
                let before = h.root.query_raid_schedule(admitted.channel_id).await?;
                let id = admitted.continuity.next_command_id;
                assert_eq!(
                    support::exchange(
                        &owner,
                        &mut admitted,
                        id,
                        COMMAND_TYPE_RAID_SCHEDULE_QUERY,
                        payload
                    )
                    .await?,
                    (CommandStatus::Rejected, Vec::new())
                );
                admitted.continuity.selected_capabilities = selected;
                let id = admitted.continuity.next_command_id;
                let (status, reply) = support::exchange(
                    &owner,
                    &mut admitted,
                    id,
                    COMMAND_TYPE_RAID_SCHEDULE_QUERY,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(decode_raid_schedule_state(&reply).map_err(debug)?, before);
                assert_eq!(
                    before,
                    RaidScheduleState {
                        raid_key: String::new(),
                        running: false,
                        committed_steps: 0,
                        active_creatures: 0,
                    }
                );
                Ok(())
            }
            .await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

const KEY: &str = "raid:porthope.stampede";
const ANNOUNCEMENT: &str = "Stampede! The Ape God has stirred up Tiquanda's elephants again!";

#[test]
fn raid_schedule_queries_follow_the_worker_announcement_and_retained_wave() -> TestResult {
    run_stampede(
        "raid_schedule_queries_follow_the_worker_announcement_and_retained_wave",
        "f_w04_stampede",
        StampedeCase::Open,
    )
}

#[test]
fn blocked_raid_wave_records_each_failed_placement_once_and_completes() -> TestResult {
    run_stampede(
        "blocked_raid_wave_records_each_failed_placement_once_and_completes",
        "f_w04_blocked",
        StampedeCase::Blocked,
    )
}

#[test]
fn raid_worker_defers_an_announcement_from_the_wrong_bundle_until_the_pin_matches() -> TestResult {
    run_stampede(
        "raid_worker_defers_an_announcement_from_the_wrong_bundle_until_the_pin_matches",
        "f_w04_bundle",
        StampedeCase::WrongBundle,
    )
}

#[test]
fn raid_worker_replays_an_unacknowledged_wave_with_the_same_actors() -> TestResult {
    run_stampede(
        "raid_worker_replays_an_unacknowledged_wave_with_the_same_actors",
        "f_w04_lost_ack",
        StampedeCase::LostAck,
    )
}

#[test]
fn raid_wave_acknowledgement_from_the_replaced_node_is_refused() -> TestResult {
    run_stampede(
        "raid_wave_acknowledgement_from_the_replaced_node_is_refused",
        "f_w04_stale_node",
        StampedeCase::StaleNode,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StampedeCase {
    Open,
    Blocked,
    WrongBundle,
    LostAck,
    StaleNode,
}

fn run_stampede(name: &'static str, tag: &'static str, case: StampedeCase) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    };
    scenario_thread::run(name, move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
            let result = stampede(&h, case).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn stampede(h: &Harness, case: StampedeCase) -> TestResult {
    let firing = id(91);
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world_id, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    // Crystal 201189f8 data-global/raids/port_hope/stampede.xml:4-7.
    let ((from_x, from_y), to) = if case == StampedeCase::Blocked {
        ((32_825, 32_666), (32_888, 32_666))
    } else {
        ((32_825, 32_667), (32_888, 32_675))
    };
    let entry_x = from_x
        + u16::from(matches!(
            case,
            StampedeCase::LostAck | StampedeCase::StaleNode
        ));
    let start = (i32::from(entry_x), i32::from(from_y), 7);
    let world = crate::map::spell_tiles::tests::movement_arena::rectangle((from_x, from_y), to, -7);
    deps.room = activated.qualified_room().clone();
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let room = deps
        .room
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.0,
                y: start.1,
                floor: start.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        start,
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        17,
        pin.clone(),
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    let reserved = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = 1;
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    admitted.continuity.selected_capabilities =
        fresh_capability_selection(&owner, &[4, 6, CAPABILITY_RAID_SCHEDULE_V1])
            .await
            .ok_or("capability selection")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_RAID_SCHEDULE_V1)
    );

    let bundle = world.base().digest();
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world_id.as_bytes().as_slice()).bind(bundle.as_slice())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
        .bind(world_id.as_bytes().as_slice()).bind(KEY).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,0,2000,$4,1)")
        .bind(world_id.as_bytes().as_slice()).bind(KEY).bind(firing.as_slice())
        .bind(bundle.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(firing.as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;

    let generation = admitted.continuity.connection_generation;
    if case == StampedeCase::WrongBundle {
        use crate::content::ProductionKey;
        use crate::gameplay_transport::raid_live::RaidEffectProgress;
        use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
        let other_world = crate::map::spell_tiles::tests::movement_arena::rectangle(
            (32_825, 32_667),
            (32_889, 32_675),
            -7,
        );
        let other_bundle = other_world.base().digest();
        assert_ne!(other_bundle, bundle);
        let other_cells = other_world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut wrong_owner = deps.owner(h, &authority);
        wrong_owner.reset_epoch = 1;
        wrong_owner.active_generation = Some(active);
        wrong_owner.movement_cells = (&other_cells).into();
        let key = ProductionKey::new(KEY).map_err(debug)?;
        let catalogue = RaidCatalogue::embedded().map_err(debug)?;
        let mut progress = RaidEffectProgress::default();
        let hub = &wrong_owner.states.server_messages;
        assert!(hub.join(admitted.game_session_id, generation));
        assert_eq!(
            wrong_owner
                .drive_raid_firing(firing, &key, &catalogue, other_bundle, 1_000, &mut progress)
                .await,
            Err(())
        );
        let pending: Vec<(i32, i16, i16)> = sqlx::query_as(
            "SELECT step_ordinal, action_kind, state FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid",
        ).bind(firing.as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(pending, [(0, 1, 1)]);
        assert_eq!(hub.take(admitted.game_session_id, generation), None);
    }
    let expected_live = if case == StampedeCase::Blocked { 0 } else { 16 };
    let mut unacknowledged = None;
    for (now, steps, running, live) in [
        (0, 0, true, 0),
        (1_000, 1, true, 0),
        (2_000, 3, false, expected_live),
    ] {
        if now == 0 && case == StampedeCase::WrongBundle {
            // This firing already reached its pending announcement at 1000 ms.
            continue;
        }
        let hub = &owner.states.server_messages;
        assert!(hub.join(admitted.game_session_id, generation));
        let shutdown = CancellationToken::new();
        let observed = tokio::time::timeout(Duration::from_secs(30), crate::gameplay_transport::first(
            async {
                loop {
                    let progress: Option<(i32, i16)> = sqlx::query_as(
                        "SELECT committed_steps,state FROM game_world_raid_channel_runs WHERE firing_id=encode($1,'hex')::uuid AND NOT EXISTS (SELECT 1 FROM game_world_raid_effects e WHERE e.firing_id=game_world_raid_channel_runs.firing_id AND e.state=1)",
                    ).bind(firing.as_slice()).fetch_optional(&h.pool).await?;
                    if progress == Some((steps, if running { 1 } else { 2 })) {
                        return Ok::<(), sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            },
            DurabilityRoot::with_background_holder(async {
                owner.run_raid_effects_with_clock(&shutdown, &|| Some(now)).await;
            }),
        )).await?.ok_or("raid worker exited before committing the stage")?;
        observed?;
        use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
        assert_eq!(
            hub.take(admitted.game_session_id, generation),
            (now == 1_000).then(|| ServerMessage::Advance(ANNOUNCEMENT.to_owned()))
        );
        assert_eq!(hub.take(admitted.game_session_id, generation), None);
        let id = admitted.continuity.next_command_id;
        let (status, bytes) = support::exchange(
            &owner,
            &mut admitted,
            id,
            COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_raid_schedule_state(&bytes).map_err(debug)?,
            RaidScheduleState {
                raid_key: KEY.to_owned(),
                running,
                committed_steps: u32::try_from(steps)?,
                active_creatures: live,
            }
        );
        if now == 1_000 && matches!(case, StampedeCase::LostAck | StampedeCase::StaleNode) {
            use crate::content::ProductionKey;
            use crate::durability::raid_runner::CommittedRaidAction;
            use crate::durability::raid_schedule::RaidWrite;
            use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
            use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;

            let catalogue = RaidCatalogue::embedded().map_err(debug)?;
            let selected = catalogue
                .get(&ProductionKey::new(KEY).map_err(debug)?)
                .ok_or("Stampede definition")?
                .select(bundle, firing)
                .map_err(debug)?;
            let owner_generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
            let wave = h
                .root
                .advance_raid_run(
                    &h.node,
                    firing,
                    channel,
                    owner_generation,
                    selected.definition.clone(),
                    2_000,
                )
                .await?
                .ok_or("pending wave")?;
            assert!(matches!(
                wave.action,
                CommittedRaidAction::Wave {
                    wave: 0,
                    inserted: 16,
                    ..
                }
            ));
            let outcomes = owner
                .apply_raid_wave(&wave, &selected, bundle)
                .await
                .map_err(debug)?
                .ok_or("placed wave")?;
            assert_eq!(outcomes.len(), 16);
            assert!(outcomes.iter().all(|outcome| outcome.placed));
            let live = deps
                .runtime
                .lock()
                .await
                .raid_creatures(firing)
                .map_err(debug)?;
            assert_eq!(live.len(), 16);
            let before_ack = h.root.query_raid_schedule(channel).await?;
            assert!(before_ack.running);
            assert_eq!(before_ack.committed_steps, 2);
            assert_eq!(before_ack.active_creatures, 0);
            if case == StampedeCase::StaleNode {
                let successor = super::fixture::registered_node(&h.root, 2).await?;
                super::planned_world_reset_fixtures::reset_fixture::replace(
                    h, world_id, channel, &successor,
                )
                .await?;
                let assignment = h
                    .root
                    .read_runtime_scope_assignment(RuntimeScopeRefV1::channel(world_id, channel))
                    .await
                    .map_err(debug)?
                    .ok_or("replacement assignment")?;
                assert_eq!(assignment.ownership_generation, 2);
                assert_eq!(assignment.holder, Some(successor.fact()));
                assert_eq!(
                    h.root
                        .acknowledge_raid_effect(&h.node, wave.identity, outcomes, 2_000)
                        .await?,
                    RaidWrite::CompareFailed
                );
                let pending: i16 = sqlx::query_scalar(
                    "SELECT state FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid AND step_ordinal=1",
                ).bind(firing.as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(pending, 1);
                assert_eq!(h.root.query_raid_schedule(channel).await?, before_ack);
                return Ok(());
            }
            unacknowledged = Some(live);
        }
    }
    // A completed run may still be discoverable while its creatures live.
    // Advancing it again must leave the effect trace and actors intact.
    let key = crate::content::ProductionKey::new(KEY).map_err(debug)?;
    let catalogue =
        oteryn_gameplay_encounter_rules::raid::RaidCatalogue::embedded().map_err(debug)?;
    let selected = catalogue
        .get(&key)
        .ok_or("Stampede definition")?
        .select(bundle, firing)
        .map_err(debug)?;
    let generation = crate::foundation::ScopeOwnershipGeneration::new(1).map_err(debug)?;
    assert!(
        h.root
            .advance_raid_run(
                &h.node,
                firing,
                channel,
                generation,
                selected.definition,
                2_001
            )
            .await?
            .is_none()
    );
    let trace: Vec<(i32, i16, i16, Option<bool>)> = sqlx::query_as(
        "SELECT step_ordinal,action_kind,state,cleanup FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid ORDER BY step_ordinal",
    ).bind(firing.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        trace,
        [(0, 1, 2, None), (1, 2, 2, None), (2, 3, 2, Some(false))]
    );
    let actors = deps
        .runtime
        .lock()
        .await
        .raid_creatures(firing)
        .map_err(debug)?;
    if let Some(before_ack) = unacknowledged {
        assert_eq!(
            actors, before_ack,
            "retry preserves each live actor identity"
        );
    }
    assert_eq!(
        actors.iter().filter(|actor| actor.alive).count(),
        usize::try_from(expected_live)?
    );
    let placements: Vec<(i16, bool)> = sqlx::query_as(
        "SELECT creature_index, placed FROM game_world_raid_creature_placements WHERE firing_id=encode($1,'hex')::uuid ORDER BY creature_index",
    ).bind(firing.as_slice()).fetch_all(&h.pool).await?;
    let expected: Vec<_> = (0_i16..16)
        .map(|index| (index, expected_live != 0))
        .collect();
    assert_eq!(placements, expected);
    if case == StampedeCase::Open {
        // The survivors keep the finished run discoverable. With nothing due the
        // loop reads and drives it once a second, not on each of its 25 rounds.
        let shutdown = CancellationToken::new();
        let (stopped, ledger) = crate::durability::observe_pass_ledger(tokio::time::timeout(
            Duration::from_millis(2_500),
            DurabilityRoot::with_background_holder(
                owner.run_raid_effects_with_clock(&shutdown, &|| Some(2_002)),
            ),
        ))
        .await;
        assert!(stopped.is_err(), "the raid loop must keep running");
        let mut by_site = std::collections::BTreeMap::<_, u32>::new();
        for pass in &ledger.passes {
            *by_site
                .entry((pass.site.file(), pass.site.line()))
                .or_default() += 1;
        }
        assert!(!by_site.is_empty(), "the raid loop never read its firings");
        assert!(
            by_site.values().all(|passes| *passes <= 8),
            "an idle raid loop repeated its passes: {by_site:?}"
        );
    }
    Ok(())
}
