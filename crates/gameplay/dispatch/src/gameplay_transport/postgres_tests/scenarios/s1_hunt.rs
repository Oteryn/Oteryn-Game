//! S1: Prey and daily selection precede the real kill, party split and stamina debit.
use super::*;

#[test]
fn s1_hunt_prey_stamina_daily_party_loot_and_relogin() -> TestResult {
    timed("s1-hunt", scenario)
}

fn scenario() -> TestResult {
    world_scenario!("xmech_s1", |h,
                                 request,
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
        use crate::durability::character_build::{
            BuildCause, BuildChangeRequest, BuildOccurrence, convert_vocation,
        };
        publish_pvp_field_policy(&h, fence.runtime_scope).await?;
        let formula = native.training_formula().ok_or("training formula")?;
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let after = convert_vocation(formula, &before, "monk").map_err(debug)?;
        let current = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_build(
                owner.root,
                owner.character,
                owner.holder,
                current,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(130)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
                None,
            )
            .await
            .map_err(debug)?;
        let other = peer(&h, &mut owner, admitted).await?;
        join_party(&h, &owner, admitted, other).await?;
        let toggle = oteryn_protocol_oteryn::chat::ChatIntent::Say {
            mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
            text: "/sharedxp on".into(),
        };
        assert_eq!(
            owner
                .party_shared_xp_chat_command(actor, session, 802, &toggle)
                .await
                .ok_or("shared xp")?
                .disposition,
            oteryn_protocol_oteryn::chat::ChatDisposition::Ok
        );
        assert_eq!(
            count(
                &h,
                "SELECT count(*) FROM game_parties WHERE shared_xp_enabled"
            )
            .await?,
            1
        );
        // A retained selectable rat, activated through PREY_V1; deterministic grade-10 XP.
        sqlx::query("INSERT INTO game_character_prey_slots(character_id,slot,state,creature_list,hunting_s_left,slot_epoch) VALUES(encode($1,'hex')::uuid,1,'SELECTION',ARRAY['oteryn:creature.rat'],0,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        use sha2::{Digest, Sha256};
        let prey_command = admitted.continuity.next_command_id;
        let occurrence = crate::gameplay_transport::npc_trade_command::derived(
            b"prey:command:v1",
            session,
            prey_command,
        );
        let secret = (0..4096_u32)
            .map(|n| Sha256::digest(n.to_be_bytes()).to_vec())
            .find(|secret| {
                let draw = |n: u64| {
                    let hash = Sha256::digest(
                        [
                            secret.as_slice(),
                            occurrence.as_slice(),
                            b"oteryn.prey.bonus.v1",
                            &n.to_be_bytes(),
                        ]
                        .concat(),
                    );
                    let mut bytes = [0; 8];
                    bytes.copy_from_slice(&hash[..8]);
                    u64::from_be_bytes(bytes)
                };
                draw(0) % 4 == 2 && draw(1) % 9 == 8
            })
            .ok_or("prey entropy")?;
        sqlx::query("UPDATE game_prey_decision_root SET secret=$1")
            .bind(secret)
            .execute(&h.pool)
            .await?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &crate::gameplay_transport::prey::offered(owner.offered_capabilities(), true),
            &[6, 140],
        )
        .ok_or("prey capability")?;
        let select = oteryn_protocol_oteryn::prey::encode_request(
            &oteryn_protocol_oteryn::prey::Request::Select { slot: 1, index: 1 },
        )
        .map_err(debug)?;
        let (status, bytes) = exchange(
            &owner,
            &mut admitted,
            oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY,
            &select,
        )
        .await?;
        assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
        let reply = oteryn_protocol_oteryn::prey::decode_reply(&bytes).map_err(debug)?;
        assert_eq!(
            (
                reply.slots[0].bonus,
                reply.slots[0].grade,
                reply.slots[0].hunting_seconds
            ),
            (3, 10, 7200)
        );
        let durable_prey: (String, i16, i32) = sqlx::query_as(
            "SELECT creature_key,grade,hunting_s_left FROM game_character_prey_slots WHERE slot=1",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(durable_prey, ("oteryn:creature.rat".into(), 10, 7200));
        assert!(matches!(
            owner.prey_wire(admitted, prey_command, &select).await,
            crate::gameplay_transport::guild_intent::GuildReply::Payload(_)
        ));
        assert_eq!(
            count(
                &h,
                "SELECT count(*) FROM game_character_prey_slots WHERE state='ACTIVE'"
            )
            .await?,
            1
        );
        // The only eligible creature in this isolated server-save fixture is the rat.
        let digest = room.map_revision_digest();
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'xmech-hunt',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char((statement_timestamp() AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM'))").bind(id(42).as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
            .bind(id(42).as_slice())
            .execute(&h.pool)
            .await?;
        {
            let choice = h
                .root
                .prepare_daily_boost(
                    &authority,
                    &h.node,
                    crate::durability::daily_boost::DailyBoostBinding {
                        scope: fence.runtime_scope,
                        generation: 1,
                        bundle: digest,
                        epoch: 0,
                    },
                    (
                        vec!["oteryn:creature.rat".into()],
                        vec!["fixture:unmatched-boss".into()],
                    ),
                )
                .await
                .map_err(debug)?;
            assert_eq!(choice.creature, "oteryn:creature.rat");
            owner
                .runtime
                .lock()
                .await
                .install_daily_boost(choice)
                .map_err(debug)?;
        }
        assert_eq!(
            count(&h, "SELECT count(*) FROM game_world_daily_boosts").await?,
            1
        );
        let hunt_start = owner.owner_now().get();
        // The shared fixture stops before first_entry's semantic clock load. No hunt
        // has happened yet: initialize both admission clocks at the real owner time.
        assert_eq!(
            count(&h, "SELECT count(*) FROM game_character_xp_receipts").await?,
            0
        );
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.hunting_stamina.clear();
            for player in [admitted, other] {
                states.load_stamina_at(
                    &runtime,
                    player.runtime_actor.ok_or("actor")?,
                    player.game_session_id,
                    2520,
                    hunt_start,
                );
            }
        }
        // Both members must have real recent activity. Let the peer hit the rat before the
        // leader kills it; both activity and the lethal reward use the real attack owner.
        step_west(&mut owner, actor, session).await?;
        step_west(&mut owner, actor, session).await?;
        kill_rat(&mut owner, admitted, other, pin.clone()).await?;
        // The hunt lasts a random number of 3 s attack passes (real hit chance), so it can
        // take more than a minute. Production debits 1 stamina minute for a kill within 60 s
        // of the clock loaded above and 2 after that (`HuntingClock::activity`); the fixed
        // 2519 failed whenever the misses added up past 60 s. Expect the same rule's value.
        let hunted_seconds = owner.owner_now().get() / 1_000_000 - hunt_start / 1_000_000;
        let hunted_stamina: u16 = if hunted_seconds > 60 { 2518 } else { 2519 };
        let awards:Vec<(i64,i16,i32)> = sqlx::query_as("SELECT xp_awarded,prey_percent,stamina_minutes FROM game_party_kill_xp_members ORDER BY character_id").fetch_all(&h.pool).await?;
        assert_eq!(
            awards.len(),
            2,
            "the party shares the boosted kill: {awards:?}"
        );
        assert_eq!(
            count(
                &h,
                "SELECT count(*) FROM game_party_kill_xp_receipts WHERE shared"
            )
            .await?,
            1
        );
        // Explicit numerical order: rat 5 -> daily 10 -> party pool/split -> each member's
        // personal Prey, low-level multiplier, then stamina, with one final truncation.
        let leader:(i64,i16,i32) = sqlx::query_as("SELECT xp_awarded,prey_percent,stamina_minutes FROM game_party_kill_xp_members WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(leader, (19, 40, i32::from(hunted_stamina)));
        assert_eq!(
            awards,
            [
                (19, 40, i32::from(hunted_stamina)),
                (14, 0, i32::from(hunted_stamina))
            ]
        );
        assert_eq!(
            count(&h, "SELECT base_xp FROM game_party_kill_xp_receipts").await?,
            10
        );
        // Hunting debits are live until the production checkpoint, rather than part of
        // the XP transaction. Check both sides of that persistence boundary and its replay.
        assert_eq!(
            h.root
                .read_hunting_stamina(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            2520
        );
        for player in [admitted, other] {
            let actor = player.runtime_actor.ok_or("actor")?;
            assert_eq!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .live_stamina(actor, player.game_session_id),
                Some(hunted_stamina)
            );
            assert_eq!(
                owner
                    .save_hunting_stamina(actor, player.game_session_id)
                    .await,
                crate::gameplay_transport::actor_spell::TrainingSave::Saved
            );
            let saved = snapshot(&h).await?;
            assert_eq!(
                owner
                    .save_hunting_stamina(actor, player.game_session_id)
                    .await,
                crate::gameplay_transport::actor_spell::TrainingSave::NotApplicable
            );
            assert_eq!(snapshot(&h).await?, saved);
        }
        assert_eq!(
            h.root
                .read_hunting_stamina(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            hunted_stamina
        );
        assert_eq!(
            count(
                &h,
                "SELECT chosen_kills FROM game_character_prey_slots WHERE slot=1"
            )
            .await?,
            1
        );
        assert_eq!(
            count(&h, "SELECT count(*) FROM game_character_xp_receipts").await?,
            2
        );
        assert_eq!(ledger(&h).await?.corpse_mints, 1);
        let after = snapshot(&h).await?;
        assert_eq!(
            owner.drain_kill_rewards(session).await,
            DrainOutcome::Drained
        );
        assert_eq!(snapshot(&h).await?, after);
        let corpse = owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .into_iter()
            .next()
            .ok_or("corpse")?;
        let contents = h
            .root
            .read_corpse_contents(&authority, corpse.item.item_instance_id)
            .await
            .map_err(debug)?
            .ok_or("loot")?;
        let loot = contents.first().ok_or("rat loot")?;
        // A corpse can move after the wire observation but before the transfer's
        // authoritative reach check. Keep the native handle and custody intact.
        let original = corpse.position;
        owner.runtime.lock().await
            .relocate_corpse_item(corpse.item.item_instance_id,
                crate::foundation::MovementLocalPosition { x: original.x + 10, ..original })
            .map_err(debug)?;
        assert!(matches!(owner.take_corpse_entry(
            actor,
            command(admitted, 950),
            ItemKey::Entity(corpse.identity),
            ItemKey::Instance(loot.item.item_instance_id),
        ).await, Err(crate::gameplay_transport::CorpsePickupError::TooFar)));
        assert_eq!(snapshot(&h).await?, after);
        owner.runtime.lock().await
            .relocate_corpse_item(corpse.item.item_instance_id, original)
            .map_err(debug)?;
        check_pending_featherweight(&h, &owner, admitted, &corpse, loot).await?;
        owner
            .take_corpse_entry(
                actor,
                command(admitted, 950),
                ItemKey::Entity(corpse.identity),
                ItemKey::Instance(loot.item.item_instance_id),
            )
            .await
            .map_err(debug)?;
        let location:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid),(SELECT quantity::bigint FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)").bind(loot.item.item_instance_id.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(location, (1, i64::from(loot.item.quantity)));
        let looted = snapshot(&h).await?;
        let _ = owner
            .take_corpse_entry(
                actor,
                command(admitted, 950),
                ItemKey::Entity(corpse.identity),
                ItemKey::Instance(loot.item.item_instance_id),
            )
            .await;
        assert_eq!(snapshot(&h).await?, looted);
        logout_relogin(&h, &mut owner, admitted).await?;
        assert_eq!(
            count(&h, "SELECT count(*) FROM game_party_members").await?,
            0,
            "terminal logout removes the member and dissolves the two-player party"
        );
        assert_eq!(
            h.root
                .read_hunting_stamina(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            hunted_stamina
        );
        assert_eq!(count(&h,"SELECT count(*) FROM game_character_prey_slots WHERE creature_key='oteryn:creature.rat'").await?,1);
        drop(owner);
        drop(authority);
        drop(seal);
        drop(request);
        h.cleanup().await
    })
}

async fn check_pending_featherweight(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    corpse: &oteryn_gameplay_entities::VisibleRuntimeCorpse,
    loot: &crate::durability::item_transfer::BackpackEntry,
) -> TestResult {
    use crate::durability::imbuement::{ImbuementCheckpoint, ImbuementElapsed};
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::{ItemTransferError, ItemTransferRefusal, ItemWeightLookup};
    use crate::gameplay_transport::CorpsePickupError;
    use crate::gameplay_transport::item_ref_admission::{CORPSE_PICKUP_LANE_BARRIER, NativeItemWeights};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let actor = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    let fence = owner.current_quest_fence(session).await.map_err(debug)?.ok_or("fence")?;
    let backpack = h.root.read_character_backpack(owner.character, fence.character_id)
        .await.map_err(debug)?.ok_or("backpack")?.backpack.item_instance_id;
    use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(), &[4, 6, CAPABILITY_INVENTORY_CAPACITY_V1],
    ).ok_or("capacity selection")?;
    let base = owner.observe_inventory_capacity(admitted).await.ok_or("base capacity")?;
    let native = owner.active_generation.and_then(|generation| generation.native_gameplay())
        .ok_or("native weights")?;
    let weights = NativeItemWeights(native);
    let loot_weight = weights.weight_of(&loot.item.definition).map_err(debug)? * loot.item.quantity;
    // Use a different stack class so the filler never becomes the transfer destination.
    let filler = ["oteryn:item.tibia.i3031", "oteryn:item.tibia.i3035"].into_iter()
        .find(|key| *key != loot.item.definition.production_key).ok_or("filler definition")?;
    let unit = weights.weight_of(&TypedDefinitionRef {
        family: "Item".into(),
        production_key: filler.into(),
        revision_ref: "definition-r1".into(),
    }).map_err(debug)?;
    let quantity = base.free / unit;
    assert!(quantity > 0 && loot_weight > base.free % unit);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let filler_item: Vec<u8> = sqlx::query_scalar("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(game_character_uuid_v7(),encode($1,'hex')::uuid,'Item',$2,'definition-r1',$3,1,game_character_uuid_v7()) RETURNING uuid_send(item_instance_id)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(filler).bind(i64::from(quantity))
        .fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,
            COALESCE(max(placement_ordinal),0)+1,game_character_uuid_v7() FROM game_item_container_entries WHERE parent_item_instance_id=encode($3,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).bind(admitted.world_id.as_bytes().as_slice())
        .bind(backpack.as_slice()).bind(&filler_item).execute(&mut *tx).await?;
    let (item, occurrence): (String, String) = sqlx::query_as("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
        VALUES(encode($1,'hex')::uuid,0,8,'oteryn:imbuement.featherweight','r1',3,1000,game_character_uuid_v7(),game_character_uuid_v7())
        RETURNING item_instance_id::text, applying_occurrence_id::text")
        .bind(backpack.as_slice()).fetch_one(&mut *tx).await?;
    tx.commit().await?;

    let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
    assert!(owner.checkpoint_imbuement_equipment(actor, session, fence).await);
    let active = owner.observe_inventory_capacity(admitted).await.ok_or("boosted capacity")?;
    assert!(active.free >= loot_weight);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let mut pickup = std::pin::pin!(CORPSE_PICKUP_LANE_BARRIER.scope(
        barrier.clone(),
        owner.take_corpse_entry(
            actor, command(admitted, 949), ItemKey::Entity(corpse.identity),
            ItemKey::Instance(loot.item.item_instance_id),
        ),
    ));
    tokio::select! {
        result = pickup.as_mut() => return Err(format!("pickup passed its pre-lane barrier: {result:?}").into()),
        () = barrier.0.notified() => {}
    }
    // Retain a failed expiry's exact occurrence while pickup is still outside the lane.
    // Since #3674 only a failed write suspends a retained request; a request still
    // in flight leaves its occurrences available.
    let now = owner.owner_now().get();
    owner.states.timed_items.imbuement_clocks().get_mut(&session).ok_or("imbuement clock")?
        .retain_failed_request(now, ImbuementCheckpoint {
            transaction_id: id(149),
            changes: vec![ImbuementElapsed { item, occurrence, before_ms: 1000, after_ms: 0 }],
        });
    drop(permit);
    barrier.1.notify_one();
    let picked = pickup.await;
    assert!(
        matches!(picked, Err(CorpsePickupError::Transfer(
            ItemTransferError::Refused(ItemTransferRefusal::Overweight)
        ))),
        "expired featherweight must make the pickup overweight: {picked:?}"
    );

    owner.states.timed_items.imbuement_clocks().remove(&session);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(backpack.as_slice()).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(&filler_item).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(&filler_item).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
