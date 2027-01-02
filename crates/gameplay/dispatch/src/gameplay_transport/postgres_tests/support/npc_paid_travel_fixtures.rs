use super::fixture::{Harness, debug, id, run};

use super::{Dependencies, TestResult, prepare_current_session, reset};

use crate::content::native_gameplay::test_support::activated_with_loot_tables;

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::durability::character_progression::CharacterProgressionError;

use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;

use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};

use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use oteryn_protocol_oteryn::world_spatial::StepDirection;

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::sync::Arc;

pub(super) async fn talk(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    dependencies: &Dependencies,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult<crate::gameplay_transport::npc_command::NpcTalkOutcome> {
    let result = dispatch_talk(owner, dependencies, npc, command_id, text).await?;
    assert_eq!(
        result.disposition,
        NpcIntentDisposition::Ok,
        "command {command_id} {text}: {}",
        line(&result)
    );
    Ok(result)
}

pub(super) async fn dispatch_talk(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    dependencies: &Dependencies,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult<crate::gameplay_transport::npc_command::NpcTalkOutcome> {
    let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(owner.root);
    let fence = owner
        .current_quest_fence_within(&budget, dependencies.admitted.game_session_id)
        .await
        .map_err(|_| "current fence")?
        .ok_or("live session")?
        .item_fence();
    drop(budget);
    Ok(owner
        .npc_talk(
            dependencies.actor,
            UseCommand {
                game_session_id: dependencies.admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
        )
        .await)
}

pub(super) fn line(outcome: &crate::gameplay_transport::npc_command::NpcTalkOutcome) -> String {
    outcome
        .conversation
        .as_ref()
        .map(|conversation| conversation.lines.join(" "))
        .unwrap_or_default()
}

// Poll the real command until its departure is frozen, then drop the future
// as a disconnected stream would. The Character slot keeps the command
// pending after the hold is visible.
async fn drop_held_travel(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
) -> TestResult {
    use std::future::{Future, poll_fn};
    use std::task::Poll;
    let mut departure = std::pin::pin!(owner.npc_talk(actor, command, intent));
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        poll_fn(|cx| match departure.as_mut().poll(cx) {
            Poll::Ready(_) => Poll::Ready(Err("departure completed before disconnect")),
            Poll::Pending if owner.states.newhaven_travel.held(command.game_session_id) => {
                Poll::Ready(Ok(()))
            }
            Poll::Pending => Poll::Pending,
        }),
    )
    .await??;
    Ok(())
}

// A fare refused while the stream was lost still releases the travel hold,
// and the resumed stream replays the original NPC result.
async fn reconcile_unaffordable_fare(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    npc: EntityRef,
    original_disposition: NpcIntentDisposition,
) -> TestResult {
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    use oteryn_protocol_oteryn::{
        decode_command_result, decode_wire_envelope, npc_service::decode_npc_intent_result,
    };

    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fare fence")?
        .ok_or("fare session")?;
    let ingress = &owner.states.command_ingress;
    ingress.admit(session);
    let mut stream = SessionCommandStream::open(Some(ingress), &admitted).ok_or("fare stream")?;
    let original = admitted.continuity.next_command_id;
    assert!(matches!(
        stream
            .begin(
                original,
                admitted.continuity.connection_generation,
                admitted.continuity.server_sequence,
                false
            )
            .map_err(debug)?,
        CommandAction::Execute
    ));
    let blocked = owner.revision_sequencer.acquire(fence.character_id).await;
    drop_held_travel(
        owner,
        deps.actor,
        UseCommand {
            game_session_id: session,
            command_id: original,
            item_fence: Some(fence.item_fence()),
        },
        NpcTalkIntent {
            npc_actor: npc,
            text: "yes".into(),
        },
    )
    .await?;
    drop(blocked);
    admitted.continuity.next_command_id = stream.next_command_id();
    drop(stream);

    assert!(
        owner
            .reconcile_spells_before_control_loss(deps.actor, session)
            .await
    );
    ingress
        .recover_trade_continuity(&mut admitted)
        .ok_or("refusal continuity")?;
    assert!(ingress.resumable(&admitted));
    admitted.continuity.connection_generation += 1;
    let mut resumed = SessionCommandStream::open(Some(ingress), &admitted).ok_or("resumed fare")?;
    let CommandAction::Replay(frame, _) = resumed
        .begin(
            original,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        )
        .map_err(debug)?
    else {
        return Err("refused fare did not replay its original result".into());
    };
    let envelope = decode_wire_envelope(&frame)?;
    let result = decode_command_result(envelope.payload())?;
    assert_eq!(
        decode_npc_intent_result(result.payload).map_err(debug)?,
        original_disposition
    );
    assert!(
        !owner
            .states
            .newhaven_travel
            .holds
            .lock()
            .map_err(|_| "travel holds")?
            .contains_key(&session),
        "refused fare must release the travel slot"
    );
    eprintln!("POSTGRES_CASE_COMPLETED lost_unaffordable_fare");
    Ok(())
}

pub(super) fn scenario_with_reward_callback() -> TestResult {
    scenario(true)
}

pub(super) fn scenario(reward_fixture: bool) -> TestResult {
    scenario_with_tour_pin(reward_fixture, false)
}

/// Characters 41 and 60 celebrated their wedding one minute ago.
pub(super) async fn seed_wedding(h: &Harness) -> TestResult {
    let actor = sqlx::types::Uuid::from_bytes(id(41));
    let partner = sqlx::types::Uuid::from_bytes(id(60));
    let receipt = sqlx::types::Uuid::from_bytes(id(140));
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_marriage_receipts(
        purchase_occurrence_id, character_id, account_id, command_session_id, command_id, request_binding,
        npc_key, npc_identity, npc_generation, original_character_revision, committed_character_revision,
        level_before, level_after, experience_before, experience_after, profile_revision, ruleset_revision,
        content_revision, simulation_revision, evidence_revision, declaration_revision, policy_revision,
        reward_revision, committed_at, partner_id, operation, wire_binding, actor_before,
        actor_after, partner_before, partner_after, reply, world_id)
        SELECT $3, s.character_id, r.account_id, $4, 1, sha256(uuid_send($3)),
        'oteryn:npc.lynda', uuid_send($3), 1, s.character_revision, s.character_revision + 1,
        s.level, s.level, s.total_experience, s.total_experience, s.profile_revision, s.ruleset_revision,
        s.content_revision, s.simulation_revision, s.evidence_revision, s.declaration_revision, s.policy_revision,
        s.reward_revision, floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint - 60000, $2,
        4, sha256(uuid_send($3)), game_marriage_after('null', $1, $2, 3, $3),
        game_marriage_after(game_marriage_after('null', $1, $2, 3, $3), $1, $2, 2, $3),
        game_marriage_after('null', $2, $1, 3, $3),
        game_marriage_after(game_marriage_after('null', $2, $1, 3, $3), $2, $1, 2, $3),
        'You are now married. Take your engraved wedding ring.', r.world_id
        FROM game_character_progression_state s JOIN game_character_roots r USING(character_id)
        WHERE s.character_id=$1")
        .bind(actor).bind(partner).bind(receipt).bind(sqlx::types::Uuid::from_bytes(id(50)))
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_marriages
        SELECT character_id, partner_id, 2, 2, $3 FROM (VALUES ($1::uuid,$2::uuid),($2,$1)) AS pair(character_id,partner_id)")
        .bind(actor).bind(partner).bind(receipt).execute(&mut *tx).await?;
    // The receipt is a link of the Character revision chain, so the root moves with it
    // (npc_marriage.rs). Otherwise the next real writer reuses its revision and is refused.
    for root in [
        "UPDATE game_character_roots SET character_revision=character_revision+1 WHERE character_id=$1",
        "UPDATE game_character_progression_state SET character_revision=character_revision+1 WHERE character_id=$1",
    ] {
        sqlx::query(root).bind(actor).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(super) fn scenario_with_tour_pin(reward_fixture: bool, foreign_pin: bool) -> TestResult {
    scenario_with_client(reward_fixture, foreign_pin, None)
}

pub(super) fn scenario_with_client(
    reward_fixture: bool,
    foreign_pin: bool,
    client: Option<super::ClientExercise>,
) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(
            admin,
            if reward_fixture {
                "engnpc_paid_confirmation"
            } else {
                "npc_paid_travel"
            },
            true,
            false,
        )
        .await?;
        eprintln!("POSTGRES_STARTED TRAVEL npc_paid_travel");
        prepare_current_session(&h).await?;
        let achievement_key = "oteryn:achievement/ship_s_kobold";
        super::achievement_granters::seed_progress(&h, achievement_key, 1248).await?;
        let high_flyer = "oteryn:achievement/high_flyer";
        super::achievement_granters::seed_progress(&h, high_flyer, 999).await?;
        let steampunked = "oteryn:achievement/steampunked";
        super::achievement_granters::seed_progress(&h, steampunked, 99).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let bundle = travel_world(world, &[])?;
        let base_room = pin.qualified_room().clone();
        let cells = bundle
            .movement_cells(base_room.movement_cells())
            .map_err(debug)?;
        let start = bundle.start();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        );
        let mut dependencies = Dependencies::with_content(
            channel_pin.clone(),
            base_room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        // One player plus each NPC placed by this scenario.
        let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
            world,
            dependencies.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4 + S10T_CAPTAINS.len(),
            channel_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(dependencies.admitted.game_session_id)
            .map_err(debug)?;
        dependencies.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        dependencies.admitted.runtime_actor = Some(dependencies.actor);
        dependencies.runtime = tokio::sync::Mutex::new(runtime);
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let coordinator = SpellPremiumCoordinator::new(
            consumer,
            Some(clock.clone()),
            Some(activation.clone()),
            Some(h.root.clone()),
        );
        let free = SpellPremiumCoordinator::new(
            Arc::default(),
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let mut owner = dependencies.owner(&h, &authority);
        if reward_fixture {
            let source =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            let mut callback = oteryn_gameplay_quests::quest::reward_callbacks::load()
                .map_err(debug)?
                .into_iter()
                .find(|c| c.key == "oteryn:quest-reward/knight-sword")
                .ok_or("registered reward fixture")?;
            let transition = source
                .catalogue()
                .transition(&callback.key)
                .ok_or("registered reward transition")?
                .clone();
            let tracks = transition
                .effects
                .iter()
                .map(|effect| {
                    source
                        .catalogue()
                        .track(&effect.track)
                        .cloned()
                        .ok_or("registered reward track")
                })
                .collect::<Result<Vec<_>, _>>()?;
            // Bind only this reward; unrelated native NPC programmes keep the
            // original travel fixture's inactive state throughout the route matrix.
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::QuestStateCatalogue::new(
                    "content-1",
                    tracks,
                    vec![transition],
                )
                .map_err(debug)?,
            ));
            callback.npc = "oteryn:npc.captain_bluebear".into();
            callback.topic = 0;
            callback.next_topic = 0;
            callback.keywords = vec!["yes".into()];
            callback.carried_item = None;
            callback.storage.clear();
            callback.state_ops.clear();
            callback.participants.clear();
            callback.requires.clear();
            owner
                .states
                .npc_conversations
                .fixture_reward_callbacks(vec![callback])?;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.premium_coordinator = Some(&coordinator);
        owner.admit_premium(id(40), dependencies.admitted.game_session_id);
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(book));
        let session = dependencies.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = dependencies.runtime.lock().await;
            runtime
                .initialize_first_entry_position(dependencies.actor)
                .map_err(debug)?;
            let spot = runtime
                .read_actor_position(dependencies.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: {
                            let mut npcs = vec![
                                NpcPlacements {
                                    key: "oteryn:npc.captain_bluebear".into(),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + 1)?,
                                        y: u16::try_from(spot.y)?,
                                        direction: MovementFacing::South,
                                    }],
                                },
                                NpcPlacements {
                                    key: "oteryn:npc.captain_seagull".into(),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + 3)?,
                                        y: u16::try_from(spot.y)?,
                                        direction: MovementFacing::South,
                                    }],
                                },
                                NpcPlacements {
                                    key: "oteryn:npc.pino".into(),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + 2)?,
                                        y: u16::try_from(spot.y)?,
                                        direction: MovementFacing::South,
                                    }],
                                },
                            ];
                            for (index, key) in S10T_CAPTAINS.iter().enumerate() {
                                npcs.push(NpcPlacements {
                                    key: format!("oteryn:npc.{key}"),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + i32::try_from(index % 7)? - 3)?,
                                        y: u16::try_from(spot.y + i32::try_from(index / 7)? + 1)?,
                                        direction: MovementFacing::South,
                                    }],
                                });
                            }
                            npcs.sort_by(|a, b| a.key.cmp(&b.key));
                            npcs
                        },
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.captain_bluebear"))
                .ok_or("Captain Bluebear")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        dependencies.initialize(&owner).await;
        dependencies.bind_current_lease(&owner).await?;
        if let Some(exercise) = client {
            let mut admitted = dependencies.admitted;
            admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(owner.current_quest_fence(session).await
                .map_err(|_| "travel fence")?.ok_or("travel session")?.item_fence());
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[3, 6],
                ).ok_or("NPC service and visible actors")?;
            let result = exercise(&h, &owner, admitted).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        if reward_fixture {
            owner.refresh_quest_session(session, true).await;
        }
        talk(&owner, &dependencies, npc, 1, "hi").await?;
        let (destination, expected) = if reward_fixture {
            ("venore", "Do you seek a passage to Venore for 170 gold?")
        } else {
            ("edron", "Do you seek a passage to Edron for 160 gold?")
        };
        let quote = talk(&owner, &dependencies, npc, 2, destination).await?;
        assert_eq!(line(&quote), expected);
        assert_eq!(
            quote.conversation.and_then(|reply| reply.open),
            Some((npc, oteryn_protocol_oteryn::npc_service::NpcConversationState::Confirming))
        );
        if reward_fixture {
            super::engnpc_paid_confirmation_fixtures::assert_quote_scope(&mut owner, &dependencies, npc)
                .await?;
        }
        let refused = talk(&owner, &dependencies, npc, 3, "yes").await?;
        assert!(
            line(&refused).contains("don't have enough money"),
            "{}",
            line(&refused)
        );
        assert!(!refused.inventory_changed);
        if !reward_fixture && !foreign_pin {
            owner.clock_origin -= std::time::Duration::from_secs(1);
            assert!(
                line(&talk(&owner, &dependencies, npc, 53, "venore").await?).contains("170 gold")
            );
            owner.clock_origin -= std::time::Duration::from_secs(1);
            Box::pin(reconcile_unaffordable_fare(
                &owner,
                &dependencies,
                npc,
                refused.disposition,
            ))
            .await?;
            owner.states.command_ingress.forget(session);
        }
        let empty: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(empty, 0);
        // Current Premium is checked by the native owner in the quote and again in COMMIT.
        owner.premium_coordinator = Some(&free);
        assert!(
            line(&talk(&owner, &dependencies, npc, 4, "edron").await?).contains("premium account")
        );
        owner.premium_coordinator = Some(&coordinator);
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        talk(&owner, &dependencies, npc, 5, "venore").await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,pz_block_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '1 minute')")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert!(line(&talk(&owner, &dependencies, npc, 6, "yes").await?).contains("blood stains"));
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // A logout block alone permits passage. Fifty carried gold plus 120 bank gold pays 170.
        sqlx::query("UPDATE game_character_pvp_state SET pz_block_until=NULL,logout_block_until=clock_timestamp()+interval '1 minute' WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "{}{}",
            crate::durability::item_fee_burn::test_support::item(
                70,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1
            ),
            crate::durability::item_fee_burn::test_support::item(
                72,
                "oteryn:item.tibia.i3031",
                "definition-r1",
                50
            )
        )))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
        sqlx::raw_sql("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
            .execute(&mut *tx)
            .await?;
        // A well-shaped migration-owner seed retains a ledger head for the bank balance.
        seed_bank(&mut tx).await?;
        tx.commit().await?;
        // Fail after payment but before arrival insertion. The transaction must roll back all value.
        sqlx::raw_sql("CREATE FUNCTION travel_test_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'TRAVEL injected arrival failure'; END; $$; CREATE TRIGGER travel_test_fail BEFORE INSERT ON game_character_pending_arrivals FOR EACH ROW EXECUTE FUNCTION travel_test_fail()").execute(&h.pool).await?;
        talk(&owner, &dependencies, npc, 7, "venore").await?;
        let current = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("session")?;
        // A confirmation must wait for the Character slot without holding the runtime lock.
        let held_slot = owner.revision_sequencer.acquire(current.character_id).await;
        let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let confirm_talk = owner.npc_talk(
            dependencies.actor,
            UseCommand {
                game_session_id: session,
                command_id: 8,
                item_fence: Some(current.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: "yes".into(),
            },
        );
        let mut confirmation = Box::pin(crate::gameplay_transport::newhaven_travel::PAID_CONFIRMATION_FENCE.scope(
            barrier.clone(), crate::durability::DurabilityRoot::with_holder_owner(confirm_talk),
        ));
        {
            use std::future::Future;
            tokio::select! {
                _ = &mut confirmation => return Err("confirmation ended before its fence read".into()),
                reached = tokio::time::timeout(std::time::Duration::from_secs(5), barrier.0.notified()) => reached?,
            }
            // A busy gameplay fence holder makes the confirmation wait, not refuse.
            let held_pass = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
            barrier.1.notify_one();
            let first = std::future::poll_fn(|cx| std::task::Poll::Ready(confirmation.as_mut().poll(cx))).await;
            assert!(first.is_pending(), "travel confirmation refused a busy gameplay fence");
            assert!(dependencies.runtime.try_lock().is_ok());
            held_pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
        }
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), &mut confirmation)
                .await
                .is_err(),
            "travel bypassed the occupied Character revision slot"
        );
        assert!(dependencies.runtime.try_lock().is_ok());
        drop(held_slot);
        let failed = confirmation.await;
        assert!(failed.unknown, "{}", line(&failed));
        assert!(owner.states.newhaven_travel.held(session));
        assert_eq!(bank(&h).await?, 200);
        assert_eq!(fees(&h).await?, 0);
        let carried: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(carried, 50);
        sqlx::raw_sql("DROP TRIGGER travel_test_fail ON game_character_pending_arrivals; DROP FUNCTION travel_test_fail()").execute(&h.pool).await?;
        let request = {
            let holds = owner
                .states
                .newhaven_travel
                .holds
                .lock()
                .map_err(|_| "holds")?;
            match &holds.get(&session).ok_or("held travel")?.route {
                crate::gameplay_transport::newhaven_travel::Departure::Paid(request) => {
                    (**request).clone()
                }
                _ => return Err("paid request".into()),
            }
        };
        let mut slot = owner.revision_sequencer.acquire(current.character_id).await;
        assert_eq!(
            slot.cursor(&h.root, &authority).await.map_err(debug)?,
            current.expected_character_revision
        );
        // Model another owner advancing the root after this slot cached its revision.
        let competing = CharacterRevisionSequencer::new();
        let successor = competing
            .acquire(current.character_id)
            .await
            .commit_experience(&h.root, &authority, &h.node, current, xp_request()?, None)
            .await
            .map_err(debug)?;
        assert!(matches!(
            successor,
            crate::durability::character_progression::ExperienceCommitOutcome::Committed(_)
        ));
        assert!(matches!(
            slot.commit_npc_travel(
                &h.root,
                &authority,
                &h.node,
                current,
                request.clone(),
                &coordinator
            )
            .await,
            Err(CharacterProgressionError::CharacterRevisionMismatch)
        ));
        assert_eq!(bank(&h).await?, 200);
        assert_eq!(fees(&h).await?, 0);
        let untouched: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_newhaven_travel_receipts), \
                    (SELECT count(*) FROM game_character_pending_arrivals)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(untouched, (0, 0));
        super::achievement_granters::assert_progress(
            &h,
            achievement_key,
            1248,
            false,
            "oteryn:npc-travel",
        )
        .await?;
        assert_eq!(
            slot.cursor(&h.root, &authority).await.map_err(debug)?.get(),
            current.expected_character_revision.get() + 1,
            "a refused stale revision must invalidate the cached cursor"
        );
        // Simulate COMMIT acknowledged by PostgreSQL but lost to the connection.
        assert!(
            slot.commit_npc_travel(
                &h.root,
                &authority,
                &h.node,
                current,
                request.clone(),
                &coordinator
            )
            .await
            .map_err(debug)?
            .map_err(debug)?
            .is_some()
        );
        drop(slot);
        assert_eq!(bank(&h).await?, 80);
        assert_eq!(fees(&h).await?, 1);
        // Paid departure alone is not the donor's completed teleport.
        super::achievement_granters::assert_progress(
            &h,
            achievement_key,
            1248,
            false,
            "oteryn:npc-travel",
        )
        .await?;
        let resumed = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 8,
                    item_fence: Some(current.item_fence()),
                },
            )
            .await
            .ok_or("resume retained travel")?;
        assert!(!resumed.unknown);
        assert!(resumed.inventory_changed);
        let position = dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map_err(debug)?
            .position();
        assert_eq!((position.x, position.y, position.floor), (32954, 32022, 6));
        let saved:(i32,i32,i16)=sqlx::query_as("SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(saved, (32954, 32022, 6));
        let carried: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(carried, 0);
        let pending: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_pending_arrivals")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(pending, 0);
        super::achievement_granters::assert_progress(
            &h,
            achievement_key,
            1249,
            false,
            "oteryn:npc-travel",
        )
        .await?;
        assert_eq!(
            owner
                .revision_sequencer
                .acquire(current.character_id)
                .await
                .commit_npc_travel(
                    &h.root,
                    &authority,
                    &h.node,
                    current,
                    request.clone(),
                    &coordinator
                )
                .await
                .map_err(debug)?
                .map_err(debug)?,
            None
        );
        assert_eq!(bank(&h).await?, 80);
        assert_eq!(fees(&h).await?, 1);
        // Replaying old work under a forged successor session generation cannot reacquire authority.
        let mut stale = current;
        stale.connection_generation =
            crate::foundation::ConnectionGeneration::new(current.connection_generation.get() + 1)
                .map_err(debug)?;
        assert!(
            owner
                .revision_sequencer
                .acquire(stale.character_id)
                .await
                .commit_npc_travel(&h.root, &authority, &h.node, stale, request, &coordinator)
                .await
                .is_err()
        );
        assert_eq!(fees(&h).await?, 1);
        // The same production talk owner serves Premium carpets and their route-specific discount.
        super::achievement_granters::assert_progress(
            &h,
            achievement_key,
            1249,
            false,
            "oteryn:npc-travel",
        )
        .await?;
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        sqlx::query("UPDATE game_newhaven_travel_receipts SET arrived_at=clock_timestamp()-interval '4 seconds'").execute(&h.pool).await?;
        let pilot = {
            let mut runtime = dependencies.runtime.lock().await;
            runtime
                .place_admitted_respawn(
                    dependencies.actor,
                    session,
                    Some(crate::foundation::MovementLocalPosition {
                        x: 32310,
                        y: 32210,
                        floor: 6,
                    }),
                    |_| true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.pino"))
                .ok_or("carpet pilot")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        talk(&owner, &dependencies, pilot, 10, "hi").await?;
        assert!(
            line(&talk(&owner, &dependencies, pilot, 11, "darashia").await?).contains("40 gold")
        );
        owner.premium_coordinator = Some(&free);
        assert!(
            line(&talk(&owner, &dependencies, pilot, 12, "yes").await?).contains("premium account")
        );
        assert_eq!(bank(&h).await?, 80);
        owner.premium_coordinator = Some(&coordinator);
        talk(&owner, &dependencies, pilot, 13, "darashia").await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,'oteryn:quest-progress/quest/u7_24/the_postman_missions/mission06','oteryn:quest.the_postman_missions_quest',13,2)").bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        assert!(
            line(&talk(&owner, &dependencies, pilot, 14, "yes").await?)
                .contains("offer has expired")
        );
        assert_eq!(bank(&h).await?, 80);
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        assert!(line(&talk(&owner, &dependencies, pilot, 15, "darama").await?).contains("30 gold"));
        let travelled = talk(&owner, &dependencies, pilot, 16, "yes").await?;
        assert!(travelled.inventory_changed);
        assert_eq!(bank(&h).await?, 50);
        assert_eq!(fees(&h).await?, 2);
        let position = dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map_err(debug)?
            .position();
        assert_eq!((position.x, position.y, position.floor), (33270, 32441, 6));
        let first_achievement = super::achievement_granters::assert_progress(
            &h,
            achievement_key,
            1250,
            true,
            "oteryn:npc-travel",
        )
        .await?;
        let occurrence: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(occurrence_id) FROM game_newhaven_travel_receipts WHERE command_id=16 AND arrived_at IS NOT NULL")
            .fetch_one(&h.pool).await?;
        assert_eq!(
            first_achievement.as_ref().map(|fact| fact.1.as_slice()),
            Some(occurrence.as_slice())
        );
        let carpet_award = super::achievement_granters::assert_progress(
            &h,
            high_flyer,
            1000,
            true,
            "oteryn:npc-travel",
        )
        .await?;
        assert_eq!(
            carpet_award.as_ref().map(|fact| fact.1.as_slice()),
            Some(occurrence.as_slice()),
            "only the placed carpet arrival qualifies"
        );
        // Arrival consumption releases the travel hold back to the ordinary Movement owner.
        // Exercise that production handoff rather than only inspecting the relocated snapshot.
        // Movement uses the owner clock; travel exhaustion uses PostgreSQL time.
        // Advance only movement so this handoff cannot spend the three-second
        // exhaustion window that the next route assertion still needs.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_millis(2100))
            .ok_or("post-travel movement clock")?;
        let (walked, _) = owner
            .tutorial_paced_step(dependencies.actor, session, StepDirection::North)
            .await;
        let walked = walked.moved_to.ok_or("post-travel walk handoff")?;
        assert_eq!(
            (
                walked.actor_position.x,
                walked.actor_position.y,
                walked.actor_position.floor
            ),
            (33270, 32440, 6)
        );
        // Exhaustion is checked before attempting a fee, unlike the donor's debit-first order.
        dependencies
            .runtime
            .lock()
            .await
            .place_admitted_respawn(
                dependencies.actor,
                session,
                Some(crate::foundation::MovementLocalPosition {
                    x: 32310,
                    y: 32210,
                    floor: 6,
                }),
                |_| true,
            )
            .map_err(debug)?;
        talk(&owner, &dependencies, pilot, 17, "hi").await?;
        assert!(
            line(&talk(&owner, &dependencies, pilot, 18, "darashia").await?)
                .contains("wait three seconds")
        );
        assert_eq!(bank(&h).await?, 50);
        assert_eq!(fees(&h).await?, 2);
        // Captain Seagull's Yalahar passage is withheld until the durable sea-route gate opens.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_newhaven_travel_receipts SET arrived_at=clock_timestamp()-interval '4 seconds'")
            .execute(&mut *tx)
            .await?;
        // The earlier fare consumed the original coin stack. Seed 200 carried gold.
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                90,
                "oteryn:item.tibia.i3035",
                "definition-r1",
                2,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($5,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(90).as_slice()).bind(id(42).as_slice()).bind(id(91).as_slice())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        let seagull = {
            let mut runtime = dependencies.runtime.lock().await;
            runtime
                .place_admitted_respawn(
                    dependencies.actor,
                    session,
                    Some(crate::foundation::MovementLocalPosition {
                        x: 32310,
                        y: 32210,
                        floor: 6,
                    }),
                    |_| true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.captain_seagull"))
                .ok_or("Captain Seagull")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        // Advance the owner clock past the previous captain's talk ingress window.
        owner.clock_origin -= std::time::Duration::from_secs(1);
        talk(&owner, &dependencies, seagull, 19, "hi").await?;
        assert!(
            line(&talk(&owner, &dependencies, seagull, 20, "yalahar").await?)
                .contains("don't sail there")
        );
        let refused = talk(&owner, &dependencies, seagull, 21, "yes").await?;
        assert!(!refused.inventory_changed);
        assert_eq!(fees(&h).await?, 2);
        assert_eq!(bank(&h).await?, 50);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,'oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/ab_dendriel','oteryn:quest.in_service_of_yalahar_quest',1,4)")
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        owner.clock_origin -= std::time::Duration::from_secs(1);
        assert!(
            line(&talk(&owner, &dependencies, seagull, 22, "yalahar").await?).contains("160 gold")
        );
        let travelled = talk(&owner, &dependencies, seagull, 23, "yes").await?;
        assert!(travelled.inventory_changed);
        let position = dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map_err(debug)?
            .position();
        assert_eq!((position.x, position.y, position.floor), (32816, 31272, 6));
        assert_eq!(fees(&h).await?, 3);
        let fare: (i64, i64) = sqlx::query_as("SELECT fare_gold_units,base_fare_gold_units FROM game_newhaven_travel_receipts WHERE route='oteryn:service.travel.captain_seagull/yalahar'")
            .fetch_one(&h.pool).await?;
        assert_eq!(fare, (160, 160));
        assert_eq!(bank(&h).await?, 50);
        let carried: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(quantity * CASE definition_production_key WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END),0)::bigint FROM game_item_instances WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid)")
            .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(carried, 40);
        eprintln!(
            "POSTGRES_EXECUTED S10S gated Yalahar refused and paid 160 gold; arrived 32816,31272,6"
        );
        // Every added captain uses the real NPC_TALK quote, payment and arrival owners.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                92,
                "oteryn:item.tibia.i3035",
                "definition-r1",
                100,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        // Earlier fare change already occupies ordinal 3. Seed after the current tail,
        // as a real placement does, so the fee planner sees distinct coin ordinals.
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,(SELECT COALESCE(MAX(placement_ordinal),0)+1 FROM game_item_container_entries WHERE parent_item_instance_id=encode($2,'hex')::uuid),encode($5,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(92).as_slice()).bind(id(42).as_slice()).bind(id(93).as_slice()).execute(&mut *tx).await?;
        // Re-close Seagull's earlier unlock so Karith's apostrophe keyword exercises refusal too.
        sqlx::query("UPDATE game_character_quest_tracks SET value=0 WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/ab_dendriel'")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let mission = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/quest/u7_24/the_postman_missions/mission01'",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await
        };
        let at_start = |stem: &str| {
            let key = format!("oteryn:npc.{stem}");
            let runtime = &dependencies.runtime;
            let actor = dependencies.actor;
            async move {
                let mut runtime = runtime.lock().await;
                runtime.place_admitted_respawn(
                    actor, session, Some(crate::foundation::MovementLocalPosition {
                        x: 32310, y: 32210, floor: 6,
                    }), |_| true,
                ).map_err(debug)?;
                let placed = runtime.visible_entities().npcs.into_iter()
                    .find(|npc| runtime.npc_key(npc.actor) == Some(key.as_str()))
                    .ok_or("placed travel contact")?;
                Ok::<_, Box<dyn std::error::Error>>(EntityRef {
                    identity: placed.actor.placement_identity(),
                    generation: placed.generation,
                })
            }
        };
        if !reward_fixture {
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?.catalogue().clone(),
            ));
            owner.refresh_quest_session(session, true).await;
            let kevin = at_start("kevin").await?;
            for (index, text) in ["hi", "yes", "mission", "yes", "yes", "yes", "yes", "yes", "yes", "yes"].into_iter().enumerate() {
                owner.clock_origin -= std::time::Duration::from_secs(1);
                talk(&owner, &dependencies, kevin, 300 + u64::try_from(index)?, text).await?;
            }
            assert_eq!(mission().await?, 1);
        }
        let mut decline_failures = Vec::new();
        let all_passages = S10T_PASSAGES.iter().chain(POSTMAN_TOUR.iter().filter(|_| !reward_fixture));
        for (index, (captain, destination, fare, tile)) in all_passages.enumerate() {
            let free_sea_route = matches!(
                (*captain, *destination),
                ("captain_bluebear" | "captain_fearless" | "captain_greyhound" | "captain_sinbeard", "yalahar")
                    | ("karith", "ab'dendriel")
            );
            owner.premium_coordinator = Some(if free_sea_route || index >= S10T_PASSAGES.len() {
                &free
            } else {
                &coordinator
            });
            let tour_stage = POSTMAN_TOUR.iter().position(|(npc, dest, ..)| npc == captain && dest == destination)
                .map(|stage| i64::try_from(stage).map(|stage| stage + 1)).transpose()?;
            if let Some(stage) = tour_stage.filter(|_| foreign_pin) {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query(
                    "UPDATE game_character_quest_states SET definition_hash=sha256('unrecognized Postman pin')
                     WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.the_postman_missions_quest'",
                ).bind(id(41).as_slice()).execute(&mut *tx).await?;
                sqlx::query(
                    "UPDATE game_character_quest_tracks SET value=$2
                     WHERE character_id=encode($1,'hex')::uuid
                       AND track_key='oteryn:quest-progress/quest/u7_24/the_postman_missions/mission01'",
                ).bind(id(41).as_slice()).bind(stage).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            sqlx::query("UPDATE game_newhaven_travel_receipts SET arrived_at=clock_timestamp()-interval '4 seconds'").execute(&h.pool).await?;
            let captain_key = format!("oteryn:npc.{captain}");
            let npc = at_start(captain).await?;
            let route = crate::content::npc_catalogue::travel::resolve(
                &model,
                &captain_key,
                &model
                    .npcs()
                    .iter()
                    .find(|(key, _)| key.key == captain_key)
                    .ok_or("S10T model")?
                    .1
                    .services,
            )
            .into_iter()
            .find(|route| route.keyword == *destination)
            .ok_or("S10T route")?;
            let command_id = 400 + u64::try_from(index)? * 12;
            owner.clock_origin -= std::time::Duration::from_secs(1);
            talk(&owner, &dependencies, npc, command_id, "hi").await?;
            if matches!(*captain, "captain_jack" | "ferryman_kamil" | "ferryman_kamil_meluna"
                | "harlow_vengoth" | "hawkhurst" | "hawkhurst_ingol" | "tonar")
            {
                let before = gold(&h).await?;
                let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                    .fetch_one(&h.pool).await?;
                // Opening these routes must still require a fresh quote before departure.
                let confirmed = talk(&owner, &dependencies, npc, command_id + 1, "yes").await?;
                assert!(!confirmed.inventory_changed);
                assert_eq!(gold(&h).await?, before);
                let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                    .fetch_one(&h.pool).await?;
                assert_eq!(after, receipts);
            }
            let civic = (*captain, *destination) == ("captain_seahorse", "oramond");
            let track = route.quest_gate.clone()
                .or_else(|| civic.then(|| "oteryn:quest-progress/rathleton/rank".to_owned()))
                .or_else(|| route.yalahar_town_gate.as_ref()
                .map(|town|format!("oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/{town}")));
            if let Some(track) = track {
                let reply = line(&talk(&owner, &dependencies, npc, command_id + 1, destination).await?);
                // Karith's quest rules, inactive under the reward fixture, ask for the town's speciality.
                let refusal = if *captain == "karith" && !reward_fixture {
                    "Or did you find something interesting there?"
                } else {
                    "don't sail there"
                };
                assert!(reply.contains(refusal), "{captain}/{destination}: {reply}");
                let quest = if civic {
                    "oteryn:quest.authored.rathleton_quest"
                } else if track.contains("explorer_society") {
                    "oteryn:quest.the_explorer_society_quest"
                } else if track.contains("the_shattered_isles") {
                    "oteryn:quest.the_shattered_isles_quest"
                } else if track.contains("apirates_tail") {
                    "oteryn:quest.a_pirates_tail"
                } else {
                    "oteryn:quest.in_service_of_yalahar_quest"
                };
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,4) ON CONFLICT(character_id,track_key) DO UPDATE SET value=excluded.value")
                    .bind(id(41).as_slice()).bind(track).bind(quest).bind(if civic { 3_i64 } else { 1 }).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            owner.clock_origin -= std::time::Duration::from_secs(1);
            let before = gold(&h).await?;
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            let request = if *captain == "eremo" { "pemaret" } else { destination };
            if *captain == "ferryman_kamil" {
                // Meluna admits newlyweds only (npc_marriage::eligible_for_honeymoon).
                let refused = talk(&owner, &dependencies, npc, 5_000, request).await?;
                assert_eq!(line(&refused), "Sorry, not possible.");
                assert_eq!(gold(&h).await?, before);
                seed_wedding(&h).await?;
                // The wedding moved the root outside the slot; the next writer reloads it.
                let character = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|_| "S10T wedding fence")?
                    .ok_or("S10T wedding session")?
                    .character_id;
                owner
                    .revision_sequencer
                    .acquire(character)
                    .await
                    .observe_home_town();
                owner.clock_origin -= std::time::Duration::from_secs(1);
            }
            let decline_text = match *captain {
                "brodrosch" | "kendra" => Some("No thanks"),
                "eremo" => Some("maybe later"),
                "karith" => Some("no"),
                _ => None,
            };
            if !reward_fixture && let Some(text) = decline_text {
                if *captain == "karith" {
                    owner.refresh_quest_session(session, true).await;
                }
                let probe = 2_000 + u64::try_from(index)? * 4;
                assert!(
                    line(&talk(&owner, &dependencies, npc, probe, request).await?)
                        .contains(&format!("{fare} gold"))
                );
                if *captain == "karith" {
                    assert_eq!(
                        owner
                            .states
                            .npc_conversations
                            .catalogue_topic_for_test(session),
                        Some(11)
                    );
                }
                owner.clock_origin -= std::time::Duration::from_secs(1);
                let actual = talk(&owner, &dependencies, npc, probe + 1, text).await?;
                let closes = owner.states.chat.engaged(session).is_none();
                let expected = if *captain == "kendra" {
                    model.npcs().iter()
                        .find(|(key, _)| key.key == captain_key)
                        .and_then(|(_, npc)| npc.bank_dialogue.as_ref())
                        .and_then(|dialogue| dialogue.keywords.iter()
                            .filter(|keyword| keyword.key == route.route.key
                                || matches!(keyword.triggers.as_slice(), [word] if route.matches_keyword(word)))
                            .flat_map(|keyword| &keyword.children)
                            .find(|child| child.triggers == ["no"]))
                        .ok_or("Kendra's catalogue decline")?.reply.join(" ")
                } else {
                    source_decline(&captain_key)?
                };
                if line(&actual) != expected || closes != (*captain == "eremo") {
                    decline_failures.push(format!(
                        "{captain} {text:?}: expected {expected:?}, got {:?}, focus closed {closes}",
                        line(&actual)
                    ));
                }
                if *captain == "karith" {
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    let topic = owner
                        .states
                        .npc_conversations
                        .catalogue_topic_for_test(session);
                    let result = dispatch_talk(&owner, &dependencies, npc, probe + 2, "yes").await?;
                    let actual = line(&result);
                    let rules: oteryn_gameplay_quests::quest::npc_rules::NpcRuleDocument =
                        serde_json::from_str(include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../../../content/dialogues/quest-rules/quest-batch3-a-in_service_of_yalahar.json"
                        )))?;
                    let expected = rules
                        .rules
                        .iter()
                        .find(|rule| rule.npc == captain_key && rule.key.ends_with("/branch-206-52-1-1"))
                        .ok_or("Karith's default yes rule")?
                        .reply
                        .join(" ");
                    if topic.is_some_and(|topic| topic != 0)
                        || result.disposition != NpcIntentDisposition::Ok
                        || actual != expected
                    {
                        decline_failures.push(format!(
                            "Karith after decline: topic {topic:?}, expected {expected:?}, got {:?} {actual:?}",
                            result.disposition
                        ));
                    }
                }
                owner.clock_origin -= std::time::Duration::from_secs(1);
                if closes {
                    talk(&owner, &dependencies, npc, probe + 3, "hi").await?;
                }
                assert_eq!(gold(&h).await?, before);
            }
            if *captain == "harlow" {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,'oteryn:quest-progress/quest/u8_4/blood_brothers/vengoth_access','oteryn:quest.blood_brothers_quest',1,4)").bind(id(41).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
                let position = dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?;
                for (harlow_step, (word, expected)) in [
                    ("take me to Vengoth", Some("looking for someone to take you to Vengoth?")),
                    ("yes please", Some("100 gold")),
                    ("no", None),
                    ("yes", None),
                    ("transportation please", Some("100 gold")),
                    ("no", None),
                    ("vengoth", Some("looking for someone to take you to Vengoth?")),
                ].into_iter().enumerate() {
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    let reply = talk(&owner, &dependencies, npc, 4_000 + u64::try_from(harlow_step)?, word).await?;
                    if let Some(expected) = expected {
                        assert!(line(&reply).contains(expected));
                    }
                    assert!(!reply.inventory_changed);
                    assert_eq!(gold(&h).await?, before);
                    assert_eq!(dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?, position);
                }
            }
            assert!(
                line(&talk(&owner, &dependencies, npc, command_id + 2, if *captain == "harlow" { "yes" } else { request }).await?)
                    .contains(&format!("{fare} gold"))
            );
            if *captain == "harlow" {
                assert_eq!(gold(&h).await?, before);
                let origin = dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?.position();
                assert_eq!((origin.x, origin.y, origin.floor), (32310, 32210, 6));
                if reward_fixture {
                    // Exercise transportation as the first settled trip in this fixture.
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    talk(&owner, &dependencies, npc, 4_007, "no").await?;
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    assert!(line(&talk(&owner, &dependencies, npc, 4_008, "transportation").await?).contains("100 gold"));
                }
            }
            // Crystal's travel children reset the topic, or ungreet for Eremo.
            let decline = match *captain {
                "brodrosch" => Some(("We would like to serve you some time.", false)),
                "captain_bluebear" => Some(("We would like to serve you some time.", false)),
                "captain_seahorse" => Some(("We would like to serve you some time.", false)),
                "eremo" => Some(("Maybe later.", true)),
                "kendra" => Some(("We would like to serve you some time.", false)),
                "uzon" => Some(("You shouldn't miss the experience.", false)),
                _ => None,
            };
            if let Some((reply, closes)) = decline {
                let declined = talk(&owner, &dependencies, npc, command_id + 3, "no").await?;
                assert_eq!(line(&declined), reply, "{captain}/{destination}");
                assert_eq!(
                    declined.conversation.as_ref().is_some_and(|c| c.open.is_none()),
                    closes,
                    "{captain}/{destination}: focus"
                );
                assert_eq!(owner.states.chat.engaged(session).is_none(), closes);
                assert_eq!(gold(&h).await?, before);
                owner.clock_origin -= std::time::Duration::from_secs(1);
                if closes {
                    talk(&owner, &dependencies, npc, command_id + 4, "hi").await?;
                }
                assert!(
                    line(&talk(&owner, &dependencies, npc, command_id + 5, request).await?)
                        .contains(&format!("{fare} gold"))
                );
            }
            if !reward_fixture && (*captain == "eremo"
                || POSTMAN_TOUR.iter().any(|(npc, dest, ..)| npc == captain && dest == destination))
            {
                let before_position = dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?;
                let before_stage = mission().await?;
                let invalid = talk(&owner, &dependencies, npc, command_id + 6, "yesterday").await?;
                assert!(!invalid.unknown, "{captain}/{destination}: invalid answer attempted a departure");
                assert_eq!(dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?, before_position);
                assert_eq!(gold(&h).await?, before);
                assert_eq!(mission().await?, before_stage);
                let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                    .fetch_one(&h.pool).await?;
                assert_eq!(after, receipts);
                owner.clock_origin -= std::time::Duration::from_secs(1);
                if owner.states.chat.engaged(session).is_none() {
                    talk(&owner, &dependencies, npc, command_id + 7, "hi").await?;
                }
                assert!(line(&talk(&owner, &dependencies, npc, command_id + 8, request).await?)
                    .contains(&format!("{fare} gold")));
                owner.clock_origin -= std::time::Duration::from_secs(1);
            }
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "S10T fence")?
                .ok_or("S10T session")?
                .item_fence();
            // Retain the exact production request across an injected transaction rollback,
            // then reconcile it and replay its durable receipt as in the original passage case.
            sqlx::raw_sql("CREATE FUNCTION s10t_travel_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'S10T injected arrival failure'; END; $$; CREATE TRIGGER s10t_travel_fail BEFORE INSERT ON game_character_pending_arrivals FOR EACH ROW EXECUTE FUNCTION s10t_travel_fail()").execute(&h.pool).await?;
            let confirmation = if !reward_fixture && (*captain == "eremo" || tour_stage.is_some()) {
                "yes please"
            } else {
                "yes"
            };
            let failed = owner
                .npc_talk(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: command_id + 9,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: confirmation.into(),
                    },
                )
                .await;
            assert!(failed.unknown, "{captain}/{destination}: {confirmation:?} did not reach the arrival transaction, got {:?}: {:?}", failed.disposition, line(&failed));
            assert_eq!(failed.disposition, NpcIntentDisposition::Rejected);
            assert_eq!(gold(&h).await?, before);
            if let Some(stage) = tour_stage {
                assert_eq!(mission().await?, stage, "rolled-back {captain} trip");
            }
            let request = {
                let holds = owner
                    .states
                    .newhaven_travel
                    .holds
                    .lock()
                    .map_err(|_| "S10T holds")?;
                match &holds.get(&session).ok_or("S10T retained travel")?.route {
                    crate::gameplay_transport::newhaven_travel::Departure::Paid(request) => {
                        (**request).clone()
                    }
                    _ => return Err("S10T paid request".into()),
                }
            };
            sqlx::raw_sql("DROP TRIGGER s10t_travel_fail ON game_character_pending_arrivals; DROP FUNCTION s10t_travel_fail()").execute(&h.pool).await?;
            let travelled = owner
                .resume_npc_bank(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: command_id + 9,
                        item_fence: Some(fence),
                    },
                )
                .await
                .ok_or("S10T reconciliation")?;
            assert!(!travelled.unknown, "{captain} {destination}: retained arrival did not finish");
            if matches!(*captain, "harlow" | "harlow_vengoth") {
                assert_eq!(line(&travelled), "Okay. Enjoy.");
            }
            assert_eq!(travelled.inventory_changed, *fare > 0);
            assert_eq!(gold(&h).await?, before - fare);
            let position = dependencies
                .runtime
                .lock()
                .await
                .read_actor_position(dependencies.actor)
                .map_err(debug)?
                .position();
            assert_eq!((position.x, position.y, position.floor), *tile);
            let saved:(i32,i32,i16)=sqlx::query_as("SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(saved, *tile);
            let current = owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "S10T replay fence")?
                .ok_or("S10T replay session")?;
            let request_occurrence = request.arrival.occurrence.as_bytes();
            assert_eq!(owner.revision_sequencer.acquire(current.character_id).await.commit_npc_travel(
                &h.root, &authority, &h.node, current, request, &owner.premium_coordinator,
            ).await.map_err(debug)?.map_err(debug)?,None);
            assert_eq!(gold(&h).await?, before - fare);
            let after: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(after, receipts + 1);
            if *captain == "harlow" {
                for (keyword, command) in [("vengoth", 4_010), ("transportation", 4_020)] {
                    sqlx::query("UPDATE game_newhaven_travel_receipts SET arrived_at=clock_timestamp()-interval '4 seconds'").execute(&h.pool).await?;
                    let npc = at_start(captain).await?;
                    let balance = gold(&h).await?;
                    let origin = dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?;
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    talk(&owner, &dependencies, npc, command, "hi").await?;
                    let mut quote = talk(&owner, &dependencies, npc, command + 1, keyword).await?;
                    if keyword == "vengoth" {
                        assert!(line(&quote).contains("looking for someone to take you to Vengoth?"));
                        owner.clock_origin -= std::time::Duration::from_secs(1);
                        quote = talk(&owner, &dependencies, npc, command + 2, "yes").await?;
                        assert_eq!(gold(&h).await?, balance);
                        assert_eq!(dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?, origin);
                    }
                    if keyword == "transportation" {
                        assert_eq!(line(&quote), "Want me to bring you to Vengoth again for 100 gold?");
                    } else {
                        assert!(line(&quote).contains("Give me 100 gold pieces"));
                    }
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                    let paid = talk(&owner, &dependencies, npc, command + 3, "yes").await?;
                    assert_eq!(line(&paid), "Okay. Enjoy.");
                    assert!(paid.inventory_changed);
                    assert_eq!(gold(&h).await?, balance - fare);
                    let arrival = dependencies.runtime.lock().await.read_actor_position(dependencies.actor).map_err(debug)?.position();
                    assert_eq!((arrival.x, arrival.y, arrival.floor), *tile);
                }
            }
            if !reward_fixture && *captain == "eremo" {
                assert_eq!(mission().await?, 1, "Eremo is outside the Postman tour");
            }
            if let Some(stage) = tour_stage {
                assert_eq!(mission().await?, stage + i64::from(!foreign_pin), "confirmed and replayed {captain} trip");
                let receipts: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_quest_receipts
                     WHERE character_id=encode($1,'hex')::uuid
                       AND transition_key='oteryn:quest-transition/postman/complete-tour-passage'",
                ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(receipts, if foreign_pin { 0 } else { stage }, "only compatible quest pins earn tour credit");
            }
            if *captain == "gurbasch" {
                let award = super::achievement_granters::assert_progress(
                    &h,
                    steampunked,
                    100,
                    true,
                    "oteryn:npc-travel",
                )
                .await?;
                assert_eq!(
                    award.as_ref().map(|fact| fact.1.as_slice()),
                    Some(request_occurrence.as_slice()),
                    "only the placed steamship arrival qualifies"
                );
            }
            eprintln!(
                "POSTGRES_EXECUTED S10T {captain} {destination} fare={fare} arrival={tile:?} replay charged once"
            );
        }
        assert!(decline_failures.is_empty(), "{}", decline_failures.join("\n"));
        if !reward_fixture && !foreign_pin {
            let kevin = at_start("kevin").await?;
            owner.clock_origin -= std::time::Duration::from_secs(1);
            talk(&owner, &dependencies, kevin, 700, "hi").await?;
            let report = talk(&owner, &dependencies, kevin, 701, "mission").await?;
            assert!(line(&report).contains("You finished the route"));
            let next = talk(&owner, &dependencies, kevin, 702, "yes").await?;
            assert!(line(&next).contains("jammed mailbox"));
            let mailbox: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/quest/u7_24/the_postman_missions/mission02'",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(mailbox, 1);
        }
        assert_eq!(
            first_achievement,
            super::achievement_granters::assert_progress(
                &h,
                achievement_key,
                1250,
                true,
                "oteryn:npc-travel",
            )
            .await?
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED P11 travel counts actual arrivals, fences and saturates"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn xp_request() -> TestResult<crate::durability::character_progression::ExperienceAwardRequest<2>> {
    use crate::domain::progression::{
        FiniteProgressionPolicy, LevelThreshold, ProgressionRevisionContext,
    };
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    use oteryn_simulation_determinism::{ExactI64, RoundingMode};
    let context = ProgressionRevisionContext {
        profile: "profile-1".into(),
        ruleset: "ruleset-1".into(),
        content: "content-1".into(),
        simulation: "simulation-1".into(),
        evidence: "evidence-1".into(),
        declaration: "declaration-1".into(),
    };
    Ok(ExperienceAwardRequest {
        occurrence: ExperienceRewardOccurrence::from_bytes(id(89)).map_err(debug)?,
        amount: ExactI64::new(5),
        context: context.clone(),
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        policy: FiniteProgressionPolicy {
            context,
            policy_revision: "policy-1".into(),
            reward_revision: "reward-1".into(),
            death_policy_revision: "death-1".into(),
            declared_difference_revision: "declaration-1".into(),
            thresholds: [
                LevelThreshold {
                    level: 50,
                    minimum_experience: ExactI64::new(1000),
                },
                LevelThreshold {
                    level: 51,
                    minimum_experience: ExactI64::new(1100),
                },
            ],
            terminal_exclusive_experience: ExactI64::new(1200),
            death_loss_numerator: 1,
            death_loss_denominator: 10,
            death_loss_rounding: RoundingMode::Floor,
        },
    })
}

async fn bank(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn fees(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=8")
            .fetch_one(&h.pool)
            .await?,
    )
}

pub(super) async fn seed_bank(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> TestResult {
    let hex = |n: u8| id(n).iter().map(|b| format!("{b:02x}")).collect::<String>();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES('{occ}'::uuid,'{op}'::uuid,'{event}'::uuid,1,sha256('seed'),'{character}'::uuid,'{account}'::uuid,'{world}'::uuid,'{channel}'::uuid,1,1,0,1,sha256('seed'),0,'{p}'::uuid,'{g}'::uuid,'{backpack}'::uuid); INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES('{entry}'::uuid,'{op}'::uuid,'{account}'::uuid,'{world}'::uuid,1,200,0,200,'{character}'::uuid); INSERT INTO game_account_bank_balances VALUES('{account}'::uuid,'{world}'::uuid,200,'{entry}'::uuid);",occ=hex(80),op=hex(81),event=hex(82),character=hex(41),account=hex(40),world=hex(42),channel=hex(43),p=hex(83),g=hex(84),backpack=hex(70),entry=hex(85)))).execute(&mut **tx).await?;
    Ok(())
}

pub(super) fn travel_world(
    world: crate::foundation::WorldId,
    extra_points: &[(u16, u16, i8)],
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self as writer, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector,
        Terrain, TerrainKind,
    };
    let manifest = Manifest {
        subareas: Default::default(),
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "engineering".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Identity::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 65535,
            max_y: 65535,
            floors: vec![-15, -7, -6, -5, -3],
        },
        palette: vec![PaletteEntry {
            key: "terrain:grass".into(),
            family: Family::Terrain,
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let points = [
        (32310u16, 32210u16, -6i8),
        (32311, 32210, -6),
        (32816, 31272, -6),
        (32954, 32022, -6),
        (33175, 31764, -6),
        (32734, 31668, -6),
        (33270, 32440, -6),
        (33270, 32441, -6),
    ];
    let mut grouped = std::collections::BTreeMap::<_, Vec<Tile>>::new();
    let mut points = points.to_vec();
    points.extend_from_slice(extra_points);
    for (_, _, _, (x, y, floor)) in S10T_PASSAGES.iter().chain(POSTMAN_TOUR) {
        let point = (
            u16::try_from(*x)?,
            u16::try_from(*y)?,
            -i8::try_from(*floor)?,
        );
        if !points.contains(&point) {
            points.push(point);
        }
    }
    for (x, y, floor) in points {
        grouped
            .entry((floor, y / 32, x / 32))
            .or_default()
            .push(Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: vec![],
                items: vec![Item {
                    palette: 0,
                    depth: 0,
                    attrs: Attrs::default(),
                }],
            });
    }
    let sectors = grouped
        .into_iter()
        .map(|((floor, sy, sx), tiles)| Sector {
            floor,
            sx,
            sy,
            tiles,
        })
        .collect::<Vec<_>>();
    let bytes = writer::write(&manifest, &sectors, &Default::default()).map_err(debug)?;
    let digest = writer::read(&bytes).map_err(debug)?.digest;
    let pins = crate::map::boot::BootPins {
        bundle: crate::map::BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            production: false,
        },
        map_revision: format!(
            "sha256:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        start: crate::map::overlay::TilePos {
            x: 32310,
            y: 32210,
            floor: -6,
        },
    };
    crate::map::boot::boot(
        &bytes,
        &pins,
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}

const S10T_CAPTAINS: &[&str] = &[
    "brodrosch",
    "captain_fearless",
    "captain_greyhound",
    "captain_jack",
    "captain_jack_rat",
    "captain_max",
    "captain_seahorse",
    "captain_sinbeard",
    "captain_waverider",
    "charles",
    "eremo",
    "ferryman_kamil",
    "ferryman_kamil_meluna",
    "harlow_vengoth",
    "harlow",
    "hawkhurst",
    "hawkhurst_ingol",
    "gurbasch",
    "jack_fate",
    "karith",
    "kendra",
    "kevin",
    "tonar",
    "uzon",
];

type Passage = (&'static str, &'static str, i64, (i32, i32, i16));

const S10T_PASSAGES: &[Passage] = &[
    ("captain_bluebear", "yalahar", 200, (32816, 31272, 6)),
    ("captain_fearless", "yalahar", 185, (32816, 31272, 6)),
    ("captain_greyhound", "yalahar", 185, (32816, 31272, 6)),
    ("captain_max", "calassa", 200, (31911, 32710, 6)),
    ("captain_sinbeard", "yalahar", 230, (32816, 31272, 6)),
    ("captain_seahorse", "oramond", 110, (33479, 31985, 7)),
    ("charles", "liberty_bay", 50, (32285, 32892, 6)),
    ("jack_fate", "goroma", 0, (32161, 32558, 6)),
    ("karith", "ab'dendriel", 160, (32734, 31668, 6)),
    ("captain_waverider", "peg leg", 50, (32346, 32625, 7)),
    ("captain_waverider", "passage", 200, (32131, 32913, 7)),
    ("captain_jack_rat", "safe", 0, (33839, 31222, 5)),
    ("captain_jack", "tibia", 0, (32204, 31756, 6)),
    ("eremo", "cormaya", 0, (33288, 31956, 6)),
    ("ferryman_kamil", "meluna", 0, (32088, 32470, 7)),
    ("ferryman_kamil_meluna", "fibula", 0, (32153, 32457, 7)),
    ("harlow_vengoth", "yalahar", 0, (32837, 31366, 7)),
    ("hawkhurst", "passage", 400, (33710, 32602, 6)),
    ("hawkhurst_ingol", "passage", 400, (33356, 31983, 7)),
    ("kendra", "thais", 180, (32259, 32262, 7)),
    ("tonar", "passage", 0, (33070, 32916, 7)),
    ("gurbasch", "kazordoon", 160, (32660, 31957, 15)),
    ("harlow", "vengoth", 100, (32858, 31549, 7)),
];

const POSTMAN_TOUR: &[Passage] = &[
    ("captain_bluebear", "carlin", 110, (32387, 31820, 6)),
    ("uzon", "edron", 50, (33193, 31783, 3)),
    ("captain_seahorse", "venore", 40, (32954, 32022, 6)),
    ("brodrosch", "cormaya", 160, (33311, 31989, 15)),
];

async fn gold(h: &Harness) -> TestResult<i64> {
    let carried:i64=sqlx::query_scalar("SELECT COALESCE(SUM(quantity * CASE definition_production_key WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END),0)::bigint FROM game_item_instances WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid)")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    Ok(carried + bank(h).await?)
}

fn source_decline(npc: &str) -> TestResult<String> {
    let declines: std::collections::BTreeMap<String, serde_json::Value> =
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../npc/src/npc_talk/travel_declines.json"
        )))?;
    let lines: Vec<String> = serde_json::from_value(declines[npc]["reply"].clone())?;
    Ok(lines.join(" "))
}
