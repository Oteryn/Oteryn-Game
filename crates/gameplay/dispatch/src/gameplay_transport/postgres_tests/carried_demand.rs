use super::fixture::{Harness, debug, id, run};
use super::{ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session};
use crate::durability::consume_transform::{
    ConsumeTransformRequest,
    carried_demand::{DEMONS_LULLABY, DemandAction},
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::reward_claim_mint::QuestRewardAdmission;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId, WorldId};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::detect_parked_command;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_quests::quest::carried_demand::SeasonalItem;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use std::future::poll_fn;
use std::task::Poll;

#[test]
fn carried_demand_seasonal_issue_care_and_return_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "carried demand test thread")?
        .map_err(Into::into)
}

/// Neither carried owner has written yet when its first read meets a busy holder: the receipt
/// read waits for it, and the read under the spell lane hands the command back for a repeat.
async fn carried_reads_meet_a_busy_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    item_fence: CurrentCharacterItemFence,
) -> TestResult {
    let intent = UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(item_fence),
    };
    let source = Some(ItemKey::Instance(id(90)));

    let held = h.root.issue_ready_semantic_pass().await?;
    let mut used = Box::pin(owner.use_carried_item_disguise(actor, command(398), &intent, source));
    assert!(
        poll_fn(|cx| Poll::Ready(used.as_mut().poll(cx)))
            .await
            .is_pending(),
        "a busy receipt read waits for the holder"
    );
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert!(used.await.is_ok(), "the released holder answers the read");

    let held = h.root.issue_ready_semantic_pass().await?;
    let parked =
        detect_parked_command(owner.use_carried_demand(actor, command(399), &intent, source, None))
            .await;
    assert!(parked.is_err(), "a busy inventory read repeats the command");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "carried_quest_demands", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let session = deps.admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "quest fence")?
            .ok_or("current quest fence")?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
            VALUES(encode($1,'hex')::uuid,1,$2,'lullaby-test',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(statement_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))")
            .bind(id(42).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
            .bind(id(42).as_slice()).execute(&mut *tx).await?;
        for (seed, appearance, quantity) in [
            (70, 2854, 1_i64),
            (90, 3120, 2),
            (92, 3583, 2),
            (94, 2966, 1),
        ] {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($5,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(format!("oteryn:item.tibia.i{appearance}"))
                .bind(quantity).bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
        for (ordinal, seed) in [(1_i64, 90), (2, 92), (3, 94)] {
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice())
                .bind(ordinal).bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        // Every carried transform proves the active Content pin of its Channel.
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&h.pool).await?;

        // The case uses the real wall clock and the existing reset owner. Move
        // the profile's calendar into the current month, keeping real care rules.
        let month: i32 = sqlx::query_scalar(
            "SELECT extract(month FROM statement_timestamp() AT TIME ZONE 'Europe/Berlin')::int",
        )
        .fetch_one(&h.pool)
        .await?;
        let profile = Box::leak(Box::new(SeasonalItem {
            month,
            starts: 1,
            closes: 32,
            ..DEMONS_LULLABY
        }));
        let weights = NativeItemWeights(native);
        let admission = QuestRewardAdmission {
            native,
            weights: &weights,
            fee_payment: None,
            actor_conditions: None,
            carried_use: None,
            creature_use: None,
            peer_use: None,
            selected_fish: None,
        };
        let command = |ordinal| -> TestResult<CommandRef> {
            Ok(CommandRef::new(
                session,
                CommandId::new(ordinal).map_err(debug)?,
            ))
        };
        let permit = owner.spell_lane_permit().await.map_err(|_| "spell permit")?;
        assert!(
            h.root
                .issue_carried_demand(
                    &authority,
                    owner.holder,
                    fence,
                    command(400)?,
                    profile,
                    admission
                )
                .await
                .map_err(debug)?
        );
        assert!(
            h.root
                .issue_carried_demand(
                    &authority,
                    owner.holder,
                    fence,
                    command(400)?,
                    profile,
                    admission
                )
                .await
                .map_err(debug)?
        );
        assert!(
            !h.root
                .issue_carried_demand(
                    &authority,
                    owner.holder,
                    fence,
                    command(401)?,
                    profile,
                    admission
                )
                .await
                .map_err(debug)?
        );
        let infant: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_carried_quest_demands WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        let infant: [u8; 16] = infant.try_into().map_err(|_| "infant identity")?;
        let request = |ordinal, source| -> TestResult<ConsumeTransformRequest> {
            Ok(ConsumeTransformRequest {
                command: command(ordinal)?,
                source,
                target: None,
                intent: ordinal.to_be_bytes().to_vec(),
            })
        };
        for completed in 0..profile.rules.goal {
            sqlx::query("UPDATE game_carried_quest_demands SET ready_at_ms=0 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(infant.as_slice()).execute(&h.pool).await?;
            let ordinal = 410 + 2 * u64::from(completed);
            let outcome = h
                .root
                .use_carried_demand(
                    &permit,
                    &authority,
                    owner.holder,
                    fence.item_fence(),
                    request(ordinal, infant)?,
                    native,
                    &weights,
                    profile,
                    DemandAction::Inspect,
                )
                .await
                .map_err(debug)?
                .ok_or("inspect")?;
            assert_eq!(
                outcome.effects["speech"].as_str(),
                Some(profile.demand(completed).prompt)
            );
            let tool = id([90, 92, 94][usize::from(completed) % 3]);
            let outcome = h
                .root
                .use_carried_demand(
                    &permit,
                    &authority,
                    owner.holder,
                    fence.item_fence(),
                    request(ordinal + 1, tool)?,
                    native,
                    &weights,
                    profile,
                    DemandAction::Offer { infant },
                )
                .await
                .map_err(debug)?
                .ok_or("offer")?;
            assert_eq!(outcome.disposition, UseDisposition::Committed);
        }
        let outcome = h
            .root
            .use_carried_demand(
                &permit,
                &authority,
                owner.holder,
                fence.item_fence(),
                request(450, [0; 16])?,
                native,
                &weights,
                profile,
                DemandAction::Return,
            )
            .await
            .map_err(debug)?
            .ok_or("return")?;
        assert_eq!(outcome.disposition, UseDisposition::Committed);
        let returned: bool = sqlx::query_scalar("SELECT returned_at IS NOT NULL FROM game_carried_quest_demands WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(infant.as_slice()).fetch_one(&h.pool).await?;
        assert!(returned);
        let lifecycle: i16 = sqlx::query_scalar("SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(infant.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(lifecycle, 2);
        drop(permit);
        carried_reads_meet_a_busy_holder(&h, &owner, deps.actor, session, fence.item_fence())
            .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
