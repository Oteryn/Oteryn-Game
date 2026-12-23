//! Native Benevola conversation -> Quest receipt -> carried debit + shared counter, one PG tx.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::world_event::changes::counters::{
    CounterKind, CounterState, Credit, CreditEvent, CreditOutcome,
    benevola::{BenevolaHandover, BenevolaSource, NPC, WOLF},
};
use crate::foundation::{
    ChannelContentPin, CharacterLease, MovementFacing, NpcPlacement, NpcPlacementTable,
    NpcPlacements,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[test]
fn worldchg_benevola_native_yes_debits_one_and_credits_ten_atomically() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("worldchg-benevola", || scenario(2, false, false))
}
#[test]
fn worldchg_benevola_keeps_wolf_when_recovery_is_inactive() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("benevola-inactive-recovery", || scenario(1, false, false))
}

#[test]
fn benevola_rejected_confirmation_cannot_commit_on_no() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("benevola-rejected-confirmation", || {
        scenario(2, true, false)
    })
}

#[test]
fn overhunting_native_capture_pickups_fence_and_complete_the_claimants_daily_run() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("overhunting-personal", || scenario(2, false, true))
}

async fn snapshot(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    let wolves: i64 = sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
        .bind(WOLF).fetch_one(&h.pool).await?;
    let recovery: i64 = sqlx::query_scalar("SELECT (state->'counts'->>1)::bigint FROM game_world_change_counters WHERE change_key='overhunting'").fetch_one(&h.pool).await?;
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_world_change_credit_receipts WHERE source_kind=3",
    )
    .fetch_one(&h.pool)
    .await?;
    let consumed: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key='oteryn:quest-transition/worldchange/benevola/handover'").fetch_one(&h.pool).await?;
    Ok((wolves, recovery, receipts, consumed))
}
fn handover_for(
    proof: &serde_json::Value,
    session: crate::foundation::GameSessionId,
    id: u64,
) -> TestResult<BenevolaHandover> {
    Ok(BenevolaHandover {
        command: crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(id).map_err(debug)?,
        ),
        source: serde_json::from_value(proof["native_npc"]["source"].clone())?,
    })
}
fn scenario(stage: u8, reject_confirmation: bool, personal: bool) -> TestResult {
    run(async move |admin| {
        let start = std::time::Instant::now();
        reset();
        let h =
            Harness::create_with_admission_seed(
                admin, if personal { "overhunting_personal" } else { "worldchg_benevola" }, true, false,
            ).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("native generation")?;
        let bundle = if personal {
            let native = active.native_gameplay().ok_or("native Item/Creature facts")?;
            Some(capture_bundle(native)?)
        } else {
            None
        };
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            bundle.as_ref().map_or_else(|| pin.qualified_room().map_revision_digest(), |world| world.map_revision_digest()),
            (32595, 31745, 7),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3,
        )?;
        let cells = bundle.as_ref().map(|world| world.movement_cells(deps.room.movement_cells())).transpose().map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        if let Some(cells) = cells.as_ref() {
            owner.movement_cells = cells.into();
        }
        owner.active_generation = Some(active);
        owner.reset_epoch = 1;
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let model = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?
        .service_model_for_project()
        .map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        assert!(book.get(NPC).is_some(), "production native Benevola");
        owner.states.chat.install_npc_talk(Arc::new(book));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Nature helper", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        deps.initialize(&owner).await;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "gameplay fence")?
            .ok_or("gameplay fence")?;
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: NPC.into(),
                            placements: vec![NpcPlacement {
                                floor: -7,
                                x: 32596,
                                y: 31745,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            runtime
                .visible_entities()
                .npcs
                .iter()
                .find(|n| runtime.npc_key(n.actor) == Some(NPC))
                .map(|n| EntityRef {
                    identity: n.actor.placement_identity(),
                    generation: n.generation,
                })
                .ok_or("source Benevola actor")?
        };
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
            .bind(world.as_bytes().as_slice()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
            .bind(world.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        let day = h.root.world_changes(world, 1).await?.ok_or("shared day")?;
        let mut state = CounterState::new(CounterKind::Overhunting, 1, false);
        state.stage = stage;
        sqlx::query("UPDATE game_world_change_counters SET state=$2 WHERE world_id=encode($1,'hex')::uuid AND change_key='overhunting'")
            .bind(world.as_bytes().as_slice()).bind(serde_json::to_value(state)?).execute(&h.pool).await?;
        // Migration-owned fixture input only. Observation/debit uses real carried custody.
        let wolves = [(WOLF, 1), (WOLF, 1)];
        super::item_look_fixtures::seed_main_backpack(&h, if personal { &[] } else { &wolves }).await?;
        let command = |id| UseCommand {
            game_session_id: session,
            command_id: id,
            item_fence: Some(fence.item_fence()),
        };
        for (id, text) in [(1, "hi"), (2, "mission")] {
            let reply = owner
                .npc_talk(
                    deps.actor,
                    command(id),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "native {text}");
        }
        if let Some(cells) = cells.as_ref() {
            exercise_personal(
                &mut owner,
                cells,
                &h,
                deps.admitted,
                deps.actor,
                npc,
                command,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let before = snapshot(&h).await?;
        assert_eq!(before, (2, 0, 0, 0));
        if stage == 2 {
            let at: i64 = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint",
            )
            .fetch_one(&h.pool)
            .await?;
            let event = CreditEvent {
                source_kind: 3,
                occurrence: id(100).to_vec(),
                credits: vec![(CounterKind::Overhunting, Credit::TrappedWolves(1))],
                counter_generations: day.counter_generations,
                occurred_at_ms: u64::try_from(at)?,
                character: None,
            };
            assert_eq!(
                h.root.credit_world_change_event(
                    &authority, &h.node, fence.runtime_scope,
                    fence.scope_ownership_generation, 1, event,
                ).await?,
                CreditOutcome::Refused,
            );
            assert_eq!(snapshot(&h).await?, before, "absent credit principal");
        }
        if reject_confirmation {
            let pending = (deps.actor, session);
            owner
                .states
                .spell_states
                .lock()
                .await
                .enchanting_pending
                .push(pending);
            let yes = owner
                .npc_talk(
                    deps.actor,
                    command(3),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: "yes".into(),
                    },
                )
                .await;
            assert_eq!(
                (yes.disposition, yes.unknown, yes.inventory_changed),
                (NpcIntentDisposition::Rejected, false, false)
            );
            assert_eq!(snapshot(&h).await?, before);
            owner
                .states
                .spell_states
                .lock()
                .await
                .enchanting_pending
                .retain(|key| *key != pending);
            let no = owner
                .npc_talk(
                    deps.actor,
                    command(4),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: "no".into(),
                    },
                )
                .await;
            assert_eq!(
                snapshot(&h).await?,
                before,
                "no cannot commit the earlier refused handover"
            );
            assert_eq!((no.unknown, no.inventory_changed), (false, false));
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let reply = owner
            .npc_talk(
                deps.actor,
                command(3),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: "yes".into(),
                },
            )
            .await;
        if stage == 1 {
            assert_eq!(snapshot(&h).await?, before, "inactive recovery must preserve custody and receipts");
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
            assert!(!reply.unknown);
            assert_eq!(
                reply.conversation.ok_or("Benevola refusal line")?.lines,
                ["You do not have any captured wolves with you."]
            );
            assert!(!reply.inventory_changed);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
        assert!(reply.inventory_changed);
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        let proof:serde_json::Value=sqlx::query_scalar("SELECT convert_from(proof,'UTF8')::jsonb FROM game_quest_callback_consumptions WHERE transition_key='oteryn:quest-transition/worldchange/benevola/handover'").fetch_one(&h.pool).await?;
        let source: BenevolaSource = serde_json::from_value(proof["native_npc"]["source"].clone())?;
        let handover = BenevolaHandover {
            command: crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(3).map_err(debug)?,
            ),
            source,
        };
        // Simulate a committed handover whose acknowledgement was lost, followed by
        // fresh snapshot conversation retirement and an advanced native owner epoch.
        let engaged = owner
            .states
            .chat
            .engaged(session)
            .ok_or("original conversation")?;
        assert!(owner.states.chat.end_engagement(session, engaged));
        owner.reset_epoch = 2;
        owner
            .states
            .npc_conversations
            .retain_benevola_for_test(fence.item_fence(), handover.clone());
        let recovered = owner
            .npc_talk(
                deps.actor,
                command(30),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: "hi".into(),
                },
            )
            .await;
        assert_eq!(recovered.disposition, NpcIntentDisposition::Ok);
        assert!(
            recovered.inventory_changed,
            "historical receipt refreshes authoritative inventory"
        );
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        // Same command with a substituted frozen source must conflict in the reader too.
        let mut changed_source = handover.clone();
        changed_source.source.npc_identity[0] ^= 1;
        assert!(
            h.root
                .reconcile_benevola_handover(&authority, fence.character_id, changed_source)
                .await
                .is_err()
        );
        let mut absent = handover.clone();
        absent.command = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(31).map_err(debug)?,
        );
        owner
            .states
            .npc_conversations
            .retain_benevola_for_test(fence.item_fence(), absent);
        let expired = owner
            .npc_talk(
                deps.actor,
                command(32),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: "hi".into(),
                },
            )
            .await;
        assert_eq!(expired.disposition, NpcIntentDisposition::Rejected);
        assert_eq!(
            snapshot(&h).await?,
            (1, 10, 1, 1),
            "missing history never re-executes stale context"
        );
        owner.reset_epoch = 1;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        for (id, text) in [(33, "hi"), (34, "mission")] {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("clock")?;
            let restarted = owner
                .npc_talk(
                    deps.actor,
                    command(id),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert_eq!(
                restarted.disposition,
                NpcIntentDisposition::Ok,
                "expired retained request must not wedge fresh {text}"
            );
        }
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        let catalogue = BenevolaHandover::catalogue("content-1").map_err(debug)?;
        let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
        // Historical Quest receipt replays before the stale pre-write Character revision.
        assert!(matches!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    fence,
                    &permit,
                    handover.clone(),
                    Arc::clone(&catalogue)
                )
                .await
                .map_err(debug)?,
            crate::durability::quest_state::QuestTransitionOutcome::AlreadyCommitted(_)
        ));
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        let mut conflict = handover.clone();
        conflict.source.npc_identity[0] ^= 1;
        assert!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    fence,
                    &permit,
                    conflict,
                    Arc::clone(&catalogue)
                )
                .await
                .is_err()
        );
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        let mut wrong = handover.clone();
        wrong.source.position[0] += 1;
        assert!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    fence,
                    &permit,
                    wrong,
                    Arc::clone(&catalogue)
                )
                .await
                .is_err()
        );
        let current = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "current fence")?
            .ok_or("current fence")?;
        let mut stale = current;
        stale.connection_generation =
            crate::foundation::ConnectionGeneration::new(current.connection_generation.get() + 1)
                .map_err(debug)?;
        let mut fresh = handover.clone();
        fresh.command = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(4).map_err(debug)?,
        );
        assert!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    stale,
                    &permit,
                    fresh,
                    Arc::clone(&catalogue)
                )
                .await
                .is_err()
        );
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        // Independently current epoch is checked before a new counter/item write.
        let mut stale_day = handover;
        stale_day.command = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(5).map_err(debug)?,
        );
        stale_day.source.world.reset_epoch = 2;
        assert!(matches!(
            h.root
                .commit_benevola_handover(
                    &authority, &h.node, current, &permit, stale_day, catalogue
                )
                .await
                .map_err(debug)?,
            crate::durability::quest_state::QuestTransitionOutcome::Refused(_)
        ));
        assert_eq!(snapshot(&h).await?, (1, 10, 1, 1));
        // A second real handover consumes the second item; the next handover has no item.
        // Its speculative shared credit MUST roll back with the custody refusal.
        let mut second = handover_for(&proof, session, 6)?;
        assert!(matches!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    current,
                    &permit,
                    second.clone(),
                    BenevolaHandover::catalogue("content-1").map_err(debug)?
                )
                .await
                .map_err(debug)?,
            crate::durability::quest_state::QuestTransitionOutcome::Committed(_)
        ));
        assert_eq!(snapshot(&h).await?, (0, 20, 2, 2));
        let latest = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "latest fence")?
            .ok_or("latest fence")?;
        second.command = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(7).map_err(debug)?,
        );
        assert!(matches!(
            h.root
                .commit_benevola_handover(
                    &authority,
                    &h.node,
                    latest,
                    &permit,
                    second,
                    BenevolaHandover::catalogue("content-1").map_err(debug)?
                )
                .await
                .map_err(debug)?,
            crate::durability::quest_state::QuestTransitionOutcome::Refused(_)
        ));
        assert_eq!(snapshot(&h).await?, (0, 20, 2, 2));
        let tracks:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE quest_key='oteryn:quest/worldchange/benevola'").fetch_one(&h.pool).await?;
        assert_eq!(tracks, 0);
        assert!(start.elapsed().as_secs_f64() > 1.0);
        println!(
            "WORLDCHG-Q PG EXECUTED: native Benevola yes, one captured wolf debit, ten shared recovery, replay, retained reconnect/epoch history, stale no-receipt recovery, wrong source, stale Character/epoch, handover writes no personal pickup credit; elapsed={:?}",
            start.elapsed()
        );
        drop(permit);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}


fn capture_bundle(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTile, NativeCrop, native_scene_with_appearances,
    };
    use oteryn_gameplay_quests::quest::capture_pickup::{OVERHUNTING_CAPTURE, OVERHUNTING_TRAP};
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x127-y124.b3"
            )),
            region: (7, 127, 124),
            bounds: (32599, 31748, 32601, 31749),
            start: (32600, 31748),
            expected: vec![ExpectedTile {
                position: (32599, 31748),
                ids: vec![4515, u32::from(OVERHUNTING_TRAP)],
                counted_entry: None,
            }],
        }],
        &[],
        &[OVERHUNTING_CAPTURE],
    )
}

async fn exercise_personal(
    owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
    cells: &crate::content::NativeEntryMovementCells,
    h: &Harness,
    mut admitted: super::AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    npc: EntityRef,
    command: impl Fn(u64) -> UseCommand,
) -> TestResult {
    use crate::foundation::MovementLocalPosition;
    use crate::gameplay_transport::{
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    use crate::map::view::{EntrySource, MapFacts};
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_gameplay_quests::quest::capture_pickup::{
        OVERHUNTING, OVERHUNTING_CAPTURE, OVERHUNTING_CREATURE,
    };

    let value = |key: &'static str| async move {
        sqlx::query_scalar::<_, i64>("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(id(41).as_slice()).bind(key).fetch_one(&h.pool).await
    };
    assert_eq!(value(OVERHUNTING.count).await?, 0);
    {
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native Creature facts")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let trap = MovementLocalPosition {
        x: 32599,
        y: 31748,
        floor: 7,
    };
    let trap_tile = crate::map::overlay::TilePos {
        x: 32599,
        y: 31748,
        floor: -7,
    };
    let map = owner.bundle_map().ok_or("retained trap region")?;
    let capture_key = || {
        map.facts
            .movement_items(trap_tile)
            .iter()
            .find_map(|entry| match entry.source {
                EntrySource::Added(id) if entry.facts.appearance_id == OVERHUNTING_CAPTURE => {
                    Some(id.get())
                }
                _ => None,
            })
    };
    assert!(
        map.facts
            .create_movement_item(trap_tile, OVERHUNTING_CAPTURE, 0, || true)
    );
    let imitation = capture_key().ok_or("ordinary movement item")?;
    let request = LoopMove {
        item: ItemKey::MapAdded(imitation),
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    assert_eq!(
        owner.move_loop_item(actor, command(99), request).await,
        LoopMoveResult::Refused(
            crate::gameplay_transport::item_move::LoopMoveRefusal::NotSupported
        )
    );
    assert_eq!(value(OVERHUNTING.count).await?, 0);
    assert!(
        map.facts
            .remove_movement_item(trap_tile, imitation, OVERHUNTING_CAPTURE)
    );
    admitted.runtime_actor = Some(actor);
    for count in 1..=OVERHUNTING.target {
        // Each captured wolf is a separate spawn source.
        let wolf = {
            let mut runtime = owner.runtime.lock().await;
            let pin = runtime.content_pin().clone();
            runtime
                .realize_native_qualification_spawn_for_source(
                    u16::try_from(count)?,
                    pin,
                    OVERHUNTING_CREATURE,
                    trap,
                )
                .map_err(debug)?
                .actor
        };
        {
            use oteryn_gameplay_world::movement::monster_map::apply_committed_step_in;
            let mut runtime = owner.runtime.lock().await;
            apply_committed_step_in(&mut runtime, cells, wolf, trap);
            assert!(!runtime.contains_live_creature(wolf));
        }
        let key = capture_key().ok_or("capture callback item")?;
        let request = LoopMove {
            item: ItemKey::MapAdded(key),
            count: None,
            target: LoopTarget::MainBackpack,
            slot: None,
        };
        let pickup = command(100 + u64::try_from(count)?);
        if count == 1 {
            assert_eq!(
                owner.move_loop_item(actor, pickup, request).await,
                LoopMoveResult::TooFar
            );
            assert_eq!(value(OVERHUNTING.count).await?, 0);
            super::autowalk_fixtures::place(
                owner,
                admitted,
                MovementLocalPosition { x: 32600, ..trap },
            )
            .await?;
        }
        assert_eq!(
            owner.move_loop_item(actor, pickup, request).await,
            LoopMoveResult::Committed
        );
        assert_eq!(
            owner.committed_loop_move(actor, pickup).await,
            crate::gameplay_transport::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
            )
        );
        assert!(map.facts.captured_movement_item(key).is_none());
        assert_eq!(value(OVERHUNTING.count).await?, count);
    }
    let credited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts q
         JOIN game_reward_claim_mint_receipts m
           ON (q.cause_id,q.cause_ordinal,q.character_id,q.created_xact_id)
            = (m.game_session_id,m.command_id,m.character_id,m.created_xact_id)
         WHERE q.transition_key=$1 AND m.claim_production_key LIKE 'oteryn:capture-pickup/%'",
    )
    .bind(
        OVERHUNTING
            .transition_key(oteryn_gameplay_quests::quest::capture_pickup::CaptureProgress::Pickup),
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(credited, OVERHUNTING.target);
    assert_eq!(snapshot(h).await?, (OVERHUNTING.target, 0, 0, 0));
    super::autowalk_fixtures::place(
        owner,
        admitted,
        MovementLocalPosition {
            x: 32595,
            y: 31745,
            floor: 7,
        },
    )
    .await?;
    // Reopen the exact service conversation before reporting. The two sentences before the
    // pickups still count against the four an actor may say in one second of the owner clock.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    for (id, text) in [(201, "hi"), (202, "mission"), (203, "yes")] {
        assert_eq!(
            owner
                .npc_talk(
                    actor,
                    command(id),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into()
                    }
                )
                .await
                .disposition,
            NpcIntentDisposition::Ok
        );
    }
    assert_eq!(value(OVERHUNTING.reported).await?, 1);
    assert_eq!(value(OVERHUNTING.count).await?, OVERHUNTING.target);
    assert_eq!(snapshot(h).await?, (OVERHUNTING.target - 1, 10, 1, 1));
    Ok(())
}
