//! Route:Hellgate ends with a reusable exit bridge, without a personal claim.
use super::annihilator_route_fixtures::use_target;
use super::fixture::{Harness, debug, run};
use super::katana_quest_journey_fixtures::walk;
use super::quest_world_callbacks_fixtures::callback;
use super::{Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::{sync::Arc, time::Instant};

#[test]
fn hellgate_exit_bridge() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "hellgate_exit_bridge",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "hellgate_exit_bridge",
                    false,
                    false,
                )
                .await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED hellgate_exit_bridge duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn play(h: &Harness) -> TestResult {
    let bridge = callback("hellgate-bridge")?;
    let lever = bridge
        .selector
        .native
        .as_ref()
        .ok_or("native Hellgate lever")?;
    let [off, on] = bridge.lever.ok_or("lever states")?;
    let [first, _, last] = bridge.passages.as_slice() else {
        return Err("Hellgate bridge span".into());
    };
    let at = tile(lever.position);
    // Begin southwest of the exit switch, after the dungeon traversal.
    let start = TilePos {
        x: at.x - 1,
        y: first.position.y,
        ..at
    };
    let key = placement_key(at, lever.ordinal).ok_or("lever key")?;
    super::reset();
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_regions(
        TilePos { y: at.y, ..start },
        TilePos {
            x: last.position.x + 1,
            y: last.position.y + 2,
            ..tile(last.position)
        },
        start,
        native,
    )?;
    let start = world.start();
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let room = activation.qualified_room();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));

    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "first fence")?
        .ok_or("first session")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    let appearance = |pos: TilePos, ordinal: u8| -> TestResult<u16> {
        let base = world
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .ok_or("map tile")?;
        let id = *base.ids().get(usize::from(ordinal)).ok_or("object")?;
        Ok(world
            .facts()
            .base_entry(pos, ordinal, id)
            .ok_or("object facts")?
            .appearance_id)
    };
    let check = |state, open| -> TestResult {
        assert_eq!(appearance(at, lever.ordinal)?, state);
        for passage in &bridge.passages {
            let pos = tile(passage.position);
            let expected = if open {
                passage.replacement.ok_or("bridge")?
            } else {
                passage.appearance
            };
            assert_eq!(appearance(pos, 0)?, expected);
            assert_eq!(world.enterable(pos), open);
        }
        Ok(())
    };
    assert_eq!(first.position.floor, at.floor + 1);
    // The shipped bridge starts open. Cycle it back to water, then restore the exit.
    check(off, true)?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    for (sequence, revision, expected, state, open) in [
        (1, 1, UseDisposition::StaleState, off, true),
        (2, 0, UseDisposition::Committed, on, true),
        (3, 0, UseDisposition::StaleState, on, true),
        (4, 1, UseDisposition::Committed, off, false),
        (5, 2, UseDisposition::Committed, on, true),
    ] {
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: revision,
        };
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            expected,
            "use {sequence}"
        );
        check(state, open)?;
    }
    // The way up is a rope spot (386) under 32626,31700. Continue from where the rope lands and
    // cross all the way to the east bank.
    super::l6_native_signs_fixtures::relocate(
        &owner,
        deps.actor,
        session,
        Position {
            x: first.position.x - 1,
            y: first.position.y + 2,
            floor: first.position.floor,
        },
    )
    .await?;
    walk(
        &mut owner,
        &mut admitted,
        TilePos {
            x: last.position.x + 1,
            ..tile(last.position)
        },
    )
    .await?;
    let mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(mints, 0);
    let tracks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE quest_key=$1")
            .bind(&bridge.quest)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(tracks, 0);
    Ok(())
}

#[test]
fn hellgate_key_purchase_requires_confirmation_and_payment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("hellgate-key", || {
        super::full_world_support::world_scenario!(
            "hellgate_key",
            |h,
             _request,
             seal,
             authority,
             world_id,
             native,
             world,
             cells,
             room,
             pin,
             deps,
             actor,
             session,
             owner,
             fence,
             admitted| {
                use super::classic_quests_fixtures::{install, talk, talk_expecting};
                use super::item_forge_fusion_fixtures::fixture::{bank, seed_bank};
                use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

                let state = load_embedded_quest_state("content-1").map_err(debug)?;
                let quest = callback("hellgate-bridge")?.quest;
                let sale = oteryn_gameplay_quests::quest::reward_callbacks::offered_for(
                    state.catalogue(),
                )?
                .into_iter()
                .find(|row| row.quest == quest && row.repeatable)
                .ok_or("Hellgate key sale")?;
                let reward = sale.give.as_ref().ok_or("copper key")?;
                let fee = i64::try_from(sale.fee.as_ref().ok_or("price")?.gold)?;
                owner.quest_catalogue = Some(Arc::new(state.catalogue().clone()));
                owner.refresh_quest_session(session, true).await;
                let [npc] = install(&owner, &admitted, [sale.npc.as_str()]).await?;
                sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                    .execute(&h.pool).await?;
                for (id, word) in [(10, "hi"), (11, "key"), (12, "no"), (13, "key")] {
                    talk(&mut owner, &admitted, npc, id, word).await?;
                    if word == "no" {
                        assert_eq!(
                            owner
                                .states
                                .npc_conversations
                                .fixture_quest_topic(session)?,
                            0
                        );
                    }
                }
                let refusal = talk_expecting(
                    &mut owner,
                    &admitted,
                    npc,
                    14,
                    "yes",
                    NpcIntentDisposition::Rejected,
                )
                .await?;
                assert_eq!(refusal, sale.failure_reply);
                assert_eq!(
                    owner
                        .states
                        .npc_conversations
                        .fixture_quest_topic(session)?,
                    0
                );

                // Fund the account only after the starter purse proved insufficient.
                seed_bank(&h).await?;
                let before = bank(&h).await? + gold(&ledger(&h).await?);
                for id in [15, 17] {
                    talk(&mut owner, &admitted, npc, id, "key").await?;
                    assert_eq!(
                        talk(&mut owner, &admitted, npc, id + 1, "yes").await?,
                        sale.reply
                    );
                    assert_eq!(
                        owner
                            .states
                            .npc_conversations
                            .fixture_quest_topic(session)?,
                        0
                    );
                }
                assert_eq!(before - bank(&h).await? - gold(&ledger(&h).await?), 2 * fee);
                let keys: Vec<(i32, String, i64)> = sqlx::query_as(
                    "SELECT k.key_number,i.definition_production_key,i.quantity FROM game_item_keys k
                     JOIN game_item_instances i USING(item_instance_id)
                     JOIN game_item_container_entries e USING(item_instance_id) WHERE i.lifecycle=1 LIMIT 3")
                    .fetch_all(&h.pool).await?;
                assert_eq!(
                    keys,
                    vec![
                        (
                            i32::from(reward.key_number.ok_or("key number")?),
                            reward.item.clone(),
                            i64::from(reward.count)
                        );
                        2
                    ]
                );
                Ok(())
            }
        )
    })
}
