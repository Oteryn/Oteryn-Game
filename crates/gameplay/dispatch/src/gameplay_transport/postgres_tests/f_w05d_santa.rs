use super::fixture::{Harness, debug, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, FreshAdmissionStore, TestResult};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{
    RewardClaimMintContent, RewardClaimMintError, RewardClaimMintOutcome, RewardClaimMintRequest,
    SANTA_PRESENT_CLAIM, SantaPresentRequest,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};

#[test]
fn f_w05d_santa_lost_gift_receipt_survives_calendar_rollover_and_fences_old_transport() -> TestResult
{
    const NAME: &str =
        "f_w05d_santa_lost_gift_receipt_survives_calendar_rollover_and_fences_old_transport";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {NAME} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "w05d_santa", true, false).await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Santa reward thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery.evidence;
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    owner.states.command_ingress.admit(admitted.game_session_id);
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let session = deps.admitted.game_session_id;
    let (current, _) = store.current_session_at(session).await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("Santa character fence")?;
    admitted.item_fence = Some(fence);
    let world = deps.admitted.world_id;
    let (controller, _) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .ok_or("Santa native content")?;
    let weights = NativeItemWeights(native);
    let index = native.item_index().ok_or("Santa item index")?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let backpack = h
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await?
        .ok_or("equipped backpack")?;
    let item = |id| -> TestResult<_> {
        let production_key = format!("oteryn:item.tibia.i{id}");
        let definition = TypedDefinitionRef {
            family: "Item".into(),
            revision_ref: index
                .revision(&production_key)
                .ok_or("Santa item revision")?
                .into(),
            production_key,
        };
        generation_item_facts(native, &definition).map_err(|error| debug(error).into())
    };
    let command = CommandRef::new(session, CommandId::new(1).map_err(debug)?);
    // Crystal 201189f8 data-global/npc/santa_claus.lua:45-56,83-122.
    // Normal group six adds candy canes before snowballs, ten of each.
    let mut contents = Vec::new();
    for id in [3599, 2992] {
        contents.push(RewardClaimMintContent {
            item: item(id)?,
            quantity: 10,
            fluid_subtype: None,
            charges_remaining: None,
            key_number: None,
            text: None,
        });
    }
    let attempt = SantaPresentRequest {
        command,
        reset_epoch: 1,
        chance: 90,
        group: 6,
        gift: Some(RewardClaimMintRequest {
            command,
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: SANTA_PRESENT_CLAIM.into(),
                revision_ref: "oteryn:santa-present.v1".into(),
            },
            source_placement: "oteryn:npc.santa_claus".into(),
            item: item(6510)?,
            quantity: 1,
            contents,
            backpack: generation_item_facts(native, &backpack.backpack.definition)
                .map_err(debug)?,
            backpack_outputs: false,
            content_revision: format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            ),
            ruleset_revision: "oteryn:santa-present.v1".into(),
            sim_revision: "oteryn:santa-present.v1".into(),
            root_text: None,
            root_charges_remaining: None,
            root_fluid_subtype: None,
            additional_items: Vec::new(),
            achievement: None,
            quest_transition: None,
            key_number: None,
        }),
    };
    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,1,$2,'santa-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2025-12-12 05:00:00+00','2025-12'),
              (encode($1,'hex')::uuid,2,$2,'santa-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2025-12-31 05:00:00+00','2025-12')")
        .bind(world.as_bytes().as_slice()).bind([7_u8; 32].as_slice()).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_world_event_epochs
        (world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
        VALUES (encode($1,'hex')::uuid,1,true,'Christmas is active.',1,ARRAY['christmas']),
               (encode($1,'hex')::uuid,2,false,'',1,ARRAY[]::text[])",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,2)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let snapshot = || async {
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM game_reward_claim_mint_receipts),
             (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1),
             (SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i6510')",
        ).bind(SANTA_PRESENT_CLAIM).fetch_one(&h.pool).await
    };
    assert!(matches!(
        h.root
            .claim_santa_present(
                &authority,
                &h.node,
                fence,
                SantaPresentRequest {
                    reset_epoch: 2,
                    ..attempt.clone()
                },
                &weights
            )
            .await,
        Err(RewardClaimMintError::AuthorityRejected)
    ));
    assert_eq!(snapshot().await?, (0, 0, 0));

    let active = |epoch| async move {
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::int WHERE world_id=encode($1,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await
    };
    active(1_i32).await?;
    // Keep the committed result only as a server-side oracle. The replacement
    // transport starts with the original request and must recover that receipt.
    let RewardClaimMintOutcome::Committed(original) = h
        .root
        .claim_santa_present(&authority, &h.node, fence, attempt.clone(), &weights)
        .await?
    else {
        return Err("first Santa gift must commit".into());
    };
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT 3",
    ).bind(original.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        children,
        [
            ("oteryn:item.tibia.i3599".to_owned(), 10),
            ("oteryn:item.tibia.i2992".to_owned(), 10),
        ]
    );

    active(2_i32).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(7)?;
    let resumed = resume_same_session(&owner, session, &token, 10, &[]).await?;
    assert_eq!(resumed.game_session_id, session);
    let successor = resumed
        .item_fence
        .ok_or("reconnected Santa character fence")?;
    assert_eq!(
        successor.connection_generation.get(),
        fence.connection_generation.get() + 1
    );
    assert!(matches!(
        h.root
            .reconcile_santa_present(&authority, &h.node, fence, attempt.clone())
            .await,
        Err(RewardClaimMintError::AuthorityRejected)
    ));
    assert_eq!(
        h.root
            .reconcile_santa_present(&authority, &h.node, successor, attempt)
            .await?,
        Some(original),
    );
    assert_eq!(snapshot().await?, (1, 1, 1));
    Ok(())
}
