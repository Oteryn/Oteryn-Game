//! Refusal, failure, replay and reload qualification.
use super::*;

pub(super) async fn run(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    use crate::domain::appearance::{
        AccountUnlocks, AppearanceContent, EarnedCosmetics, UnlockFact,
    };
    use oteryn_protocol_oteryn::world_object::{UseTarget, encode_item_use_intent};
    let key = "oteryn:item.tibia.i5907";
    let source = index
        .definition_ref("Item", key, index.revision(key).ok_or("sling")?)
        .ok_or("sling index")?;
    let unrelated_key = "oteryn:item.tibia.i25718";
    let unrelated = index
        .definition_ref(
            "Item",
            unrelated_key,
            index.revision(unrelated_key).ok_or("temple scroll")?,
        )
        .ok_or("temple scroll index")?;
    let ignored = owner
        .tame_mount(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: None,
            },
            UseIntent {
                target: UseTarget::ItemByDefinition(unrelated),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            },
            None,
            None,
            false,
        )
        .await
        .map_err(|()| "unrelated item tame_mount failed")?;
    assert!(ignored.is_none());
    assert_eq!(h.count("game_mount_taming_attempts").await?, 0);
    let use_on = |entity| UseIntent {
        target: UseTarget::ItemByDefinition(source),
        use_with: Some(entity),
        use_with_map_item: None,
        use_with_position: None,
    };
    let mut retained = admitted(owner, actor, session)?;
    let (wrong, entity) = spawn(owner, actor, "oteryn:creature.rat", 1).await?;
    let (results, next) = wire::exchange(
        owner,
        retained,
        &[encode_item_use_intent(&use_on(entity)).map_err(debug)?],
    )
    .await?;
    assert_eq!(results, [UseDisposition::NothingToUse]);
    retained = next;
    owner
        .runtime
        .lock()
        .await
        .remove_test_actor(wrong)
        .map_err(debug)?;
    let (far, entity) = spawn(owner, actor, "oteryn:creature.bear", 4).await?;
    let (results, next) = wire::exchange(
        owner,
        retained,
        &[encode_item_use_intent(&use_on(entity)).map_err(debug)?],
    )
    .await?;
    assert_eq!(results, [UseDisposition::TooFar]);
    retained = next;
    owner
        .runtime
        .lock()
        .await
        .remove_test_actor(far)
        .map_err(debug)?;
    assert_eq!(quantity(h).await?, 20);
    assert_eq!(h.count("game_mount_taming_attempts").await?, 0);
    let (target, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
    let mut stale_entity = entity;
    stale_entity.generation += 1;
    let (results, next) = wire::exchange(
        owner,
        retained,
        &[encode_item_use_intent(&use_on(stale_entity)).map_err(debug)?],
    )
    .await?;
    assert_eq!(results, [UseDisposition::NoTarget]);
    retained = next;
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    let offered = [
        OfferedCapability {
            id: 4,
            requires: &[],
        },
        OfferedCapability {
            id: 6,
            requires: &[],
        },
        OfferedCapability {
            id: 14,
            requires: &[4],
        },
        OfferedCapability {
            id: 15,
            requires: &[4],
        },
    ];
    for (selected, expected) in [
        (&[4, 6, 14][..], UseDisposition::Rejected),
        (&[4, 14, 15][..], UseDisposition::NoTarget),
    ] {
        let mut probe = retained;
        probe.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, selected).ok_or("caps")?;
        let (results, _) = wire::exchange(
            owner,
            probe,
            &[encode_item_use_intent(&use_on(entity)).map_err(debug)?],
        )
        .await?;
        assert_eq!(results, [expected]);
    }
    owner
        .runtime
        .lock()
        .await
        .remove_test_actor(target)
        .map_err(debug)?;
    assert_eq!(quantity(h).await?, 20);
    assert_eq!(h.count("game_mount_taming_attempts").await?, 0);
    // Canary Bear failure row 1 flees; row 2 breaks one slingshot; row 3 leaves
    // the live hostile bear with its normal AI/combat owner and no item consumption.
    let rule = crate::content::native_gameplay::mount_taming::rules()
        .iter()
        .find(|r| r.item_key == key)
        .ok_or("rule")?;
    owner.states.chat.admit_as(
        session,
        "Tamer",
        Some(*item_fence()?.character_id.as_bytes()),
        owner.owner_now(),
    );
    for (expected, bucket, remaining) in [(1_u8, 60_u128, 20), (2, 61, 19), (3, 62, 19)] {
        let draw = u64::try_from((bucket << 64).div_ceil(300))?;
        assert_eq!(rule.decide(draw), expected);
        let (target, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
        crate::gameplay_transport::mount_taming::test_draw::set(draw);
        let payload = encode_item_use_intent(&use_on(entity)).map_err(debug)?;
        let command = retained.continuity.next_command_id;
        let (results, next) =
            wire::exchange(owner, retained, std::slice::from_ref(&payload)).await?;
        assert_eq!(results, [UseDisposition::Committed]);
        retained = next;
        assert_eq!(quantity(h).await?, remaining);
        let alive = owner
            .runtime
            .lock()
            .await
            .current_live_creature_identity(target)
            .is_ok();
        assert_eq!(alive, expected != 1);
        assert_eq!(
            owner.states.chat.drain(session),
            [oteryn_protocol_oteryn::chat::ChatLine::Private {
                speaker_name: "Game".into(),
                text: rule.failures[usize::from(expected - 1)].text.clone()
            }]
        );
        // Fresh transport with the same original CommandRef answers its immutable receipt.
        let mut replay = retained;
        replay.continuity.next_command_id = command;
        let (results, _) = wire::exchange(owner, replay, &[payload]).await?;
        assert_eq!(results, [UseDisposition::Committed]);
        assert_eq!(quantity(h).await?, remaining);
        if alive {
            owner
                .runtime
                .lock()
                .await
                .remove_test_actor(target)
                .map_err(debug)?;
        }
    }
    assert_eq!(h.count("game_account_appearance_unlocks").await?, 0);
    assert_eq!(h.count("game_mount_taming_attempts").await?, 3);
    let (target, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
    let success = use_on(entity);
    let success_command = retained.continuity.next_command_id;
    #[cfg(not(feature = "qualification-taming"))]
    crate::gameplay_transport::mount_taming::test_draw::set(0);
    #[cfg(feature = "qualification-taming")]
    {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::{
            arm_qualification_taming_draw, mount_taming::qualification_draw::consume,
        };
        let command = CommandRef::new(session, CommandId::new(success_command).map_err(debug)?);
        assert!(arm_qualification_taming_draw(item_fence()?, command));
        assert!(!arm_qualification_taming_draw(item_fence()?, command));
        let mut stale = item_fence()?;
        stale.connection_generation = crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
        assert!(!consume(stale, command));
        let next = CommandRef::new(session, CommandId::new(success_command + 1).map_err(debug)?);
        assert!(!consume(item_fence()?, next));
        // Without the live override, this command leaves the bear alive and earns no mount.
        let draw = u64::try_from((62_u128 << 64).div_ceil(300))?;
        assert_eq!(rule.decide(draw), 3);
        crate::gameplay_transport::mount_taming::test_draw::set(draw);
    }
    let payload = encode_item_use_intent(&success).map_err(debug)?;
    let (results, next) = wire::exchange(owner, retained, std::slice::from_ref(&payload)).await?;
    assert_eq!(results, [UseDisposition::Committed]);
    retained = next;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_identity(target)
            .is_err(),
        "the routed taming success must remove the live bear",
    );
    assert_eq!(quantity(h).await?, 18);
    assert_eq!(h.count("game_account_appearance_unlocks").await?, 1);
    assert_eq!(h.count("game_account_achievements").await?, 2);
    assert_eq!(h.count("game_item_use_records").await?, 2);
    #[cfg(feature = "qualification-taming")]
    assert!(
        !crate::gameplay_transport::mount_taming::qualification_draw::consume(
            item_fence()?,
            crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(success_command).map_err(debug)?,
            ),
        ),
        "the routed taming draw must be consumed once",
    );
    // The same existing account-cosmetics view used by mount selection sees the earned key.
    let cosmetics = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .and_then(|n| n.cosmetics())
        .ok_or("cosmetics")?;
    let current = owner
        .root
        .read_current_character_appearance_state(
            owner.character,
            owner.holder,
            postgres_fixture::fence(1)?,
            cosmetics.earned_grant_keys(),
        )
        .await
        .map_err(debug)?;
    let unlocks = EarnedCosmetics {
        content: cosmetics,
        facts: &current.earned,
    };
    assert_eq!(unlocks.mount(&rule.mount_key), UnlockFact::Compatible);
    let (target, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
    let (results, next) = wire::exchange(
        owner,
        retained,
        &[encode_item_use_intent(&use_on(entity)).map_err(debug)?],
    )
    .await?;
    assert_eq!(results, [UseDisposition::RequirementNotMet]);
    retained = next;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_identity(target)
            .is_ok()
    );
    assert_eq!(quantity(h).await?, 18);
    assert_eq!(h.count("game_mount_taming_attempts").await?, 4);
    // A newly opened production durability root resolves the original receipt and ownership.
    let root = crate::durability::DurabilityRoot::connect_test_runtime(&h.database.url)?;
    assert!(root.maintain_ready_once().await?);
    runtime_role(&root).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = root.open_character_authority(&seal).await.map_err(debug)?;
    use sha2::Digest;
    let binding = sha2::Sha256::digest(&payload).into();
    let receipt = root
        .read_mount_taming_receipt(
            &authority,
            item_fence()?,
            crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(success_command).map_err(debug)?,
            ),
            binding,
        )
        .await
        .map_err(debug)?
        .ok_or("receipt")?;
    assert_eq!(receipt.outcome, 0);
    let current = root
        .read_current_character_appearance_state(
            &authority,
            &h.node,
            postgres_fixture::fence(1)?,
            cosmetics.earned_grant_keys(),
        )
        .await
        .map_err(debug)?;
    assert_eq!(
        EarnedCosmetics {
            content: cosmetics,
            facts: &current.earned
        }
        .mount(&rule.mount_key),
        UnlockFact::Compatible
    );
    // Stale connection-generation writes are refused atomically.
    let mut stale = retained;
    let mut fence = item_fence()?;
    fence.connection_generation = crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
    stale.item_fence = Some(fence);
    let (results, end) = wire::exchange_to_end(
        &WireOwner {
            owner,
            ledger: false,
            lost_ack: false,
        },
        stale,
        stale.continuity.next_command_id,
        &[encode_item_use_intent(&use_on(entity)).map_err(debug)?],
    )
    .await?;
    assert!(matches!(
        end,
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenControlLost(_)
    ));
    assert!(
        results.is_empty(),
        "a stale controller must lose control before dispatch"
    );
    assert_eq!(h.count("game_mount_taming_attempts").await?, 4);
    assert_eq!(quantity(h).await?, 18);
    rollback(owner, h, actor, retained, index).await?;
    Ok(())
}

async fn rollback(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    retained: AdmittedSession,
    index: &ItemDefinitionIndex,
) -> TestResult {
    // A deferred trigger proves COMMIT rolled back after the grant, achievements and burn
    // were staged. Its sequence records that COMMIT reached the trigger even after rollback.
    sqlx::raw_sql(
        "CREATE SEQUENCE taming_test_abort_calls;
        GRANT USAGE ON SEQUENCE taming_test_abort_calls TO oteryn_game_runtime;
        CREATE FUNCTION taming_test_abort() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            PERFORM nextval('taming_test_abort_calls');
            RAISE EXCEPTION 'MOUNTTAME injected commit rejection';
        END; $$;
        CREATE CONSTRAINT TRIGGER taming_test_abort AFTER INSERT ON game_mount_taming_attempts
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION taming_test_abort();",
    )
    .execute(&h.pool)
    .await?;
    let (target, entity) = spawn(owner, actor, "oteryn:creature.midnight_panther", 1).await?;
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let key = "oteryn:item.tibia.i12306";
    let source = index
        .definition_ref("Item", key, index.revision(key).ok_or("whip")?)
        .ok_or("whip ref")?;
    let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&UseIntent {
        target: oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(source),
        use_with: Some(entity),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    crate::gameplay_transport::mount_taming::test_draw::set(0);
    let (results, _) = wire::exchange(owner, retained, &[payload]).await?;
    let reached_commit: bool = sqlx::query_scalar("SELECT is_called FROM taming_test_abort_calls")
        .fetch_one(&h.pool)
        .await?;
    assert!(reached_commit, "deferred taming trigger must run at COMMIT");
    assert_eq!(results, [UseDisposition::Rejected]);
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(110).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(quantity, 20);
    assert_eq!(h.count("game_mount_taming_attempts").await?, 4);
    assert_eq!(h.count("game_account_appearance_unlocks").await?, 1);
    assert_eq!(h.count("game_account_achievements").await?, 2);
    assert_eq!(h.count("game_item_use_records").await?, 2);
    let runtime = owner.runtime.lock().await;
    assert_eq!(
        runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        position
    );
    assert!(runtime.current_live_creature_identity(target).is_ok());
    assert!(!runtime.actor_spell_reserved(target));
    Ok(())
}

pub(super) async fn recover_taming(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
    case: Cases,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::gameplay_transport::connection::{ControlLossResult, ControllerBinding};
    use crate::gameplay_transport::mount_taming::{STALL_MOUNT_TAMING_COMMIT, test_draw};
    use oteryn_protocol_oteryn::world_object as uses;
    use std::cell::Cell;

    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let mut retained = admitted(owner, actor, session)?;
    retained.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 15, 18],
        )
        .ok_or("creature taming recovery capabilities")?;
    assert_eq!(
        retained.continuity.selected_capabilities.as_slice(),
        &[4, 6, 15, 18]
    );
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("admitted item fence")?;
    retained.item_fence = Some(fence);
    retained.continuity.connection_generation = fence.connection_generation.get();
    retained.controller = Some(ControllerBinding {
        account_id: id(40),
        transport: AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
    });
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    owner.states.command_ingress.admit(session);
    let source = "oteryn:item.tibia.i5907";
    let source = index
        .definition_ref(
            "Item",
            source,
            index.revision(source).ok_or("sling revision")?,
        )
        .ok_or("sling definition")?;
    let (bear, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
    let bear_position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(bear)
        .map_err(debug)?
        .position();
    let payload = uses::encode_item_use_intent(&UseIntent {
        target: uses::UseTarget::ItemByDefinition(source),
        use_with: Some(entity),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    if matches!(case, Cases::CreatureReadFailed) {
        sqlx::query(
            "ALTER TABLE game_mount_taming_attempts RENAME TO unreadable_mount_taming_attempts",
        )
        .execute(&h.pool)
        .await?;
        let (replies, ended) = tokio::time::timeout(
            Duration::from_secs(30),
            wire::exchange_with(
                owner,
                retained,
                retained.continuity.next_command_id,
                std::slice::from_ref(&payload),
            ),
        )
        .await??;
        sqlx::query(
            "ALTER TABLE unreadable_mount_taming_attempts RENAME TO game_mount_taming_attempts",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(replies, [UseDisposition::Rejected]);
        assert!(owner.states.command_ingress.resumable(&ended));
        assert!(!owner.runtime.lock().await.actor_spell_reserved(bear));
        assert_eq!(h.count("game_mount_taming_attempts").await?, 0);
        return Ok(());
    }
    test_draw::set(0);
    let (replies, lost) = STALL_MOUNT_TAMING_COMMIT
        .scope(Cell::new(false), async {
            let result = tokio::time::timeout(
                Duration::from_secs(30),
                wire::exchange_with(
                    owner,
                    retained,
                    retained.continuity.next_command_id,
                    std::slice::from_ref(&payload),
                ),
            )
            .await??;
            assert!(
                STALL_MOUNT_TAMING_COMMIT.with(Cell::get),
                "actual COMMIT response held"
            );
            Ok::<_, Box<dyn std::error::Error>>(result)
        })
        .await?;
    assert!(replies.is_empty());
    assert_eq!(h.count("game_mount_taming_attempts").await?, 1);
    assert!(owner.runtime.lock().await.actor_spell_reserved(bear));
    super::super::maintain_ready(owner.root).await?;
    if matches!(case, Cases::CreatureGrace) {
        super::super::seed_control_loss(&h.pool, &owner.runtime, actor, session, -1).await?;
    } else {
        assert_eq!(
            owner
                .lose_control_for_cause(lost, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
    }
    let ingress = &owner.states.command_ingress;
    let (original, original_payload, receipt) = ingress
        .pending_use_receipt(session, lost.item_fence)
        .flatten()
        .ok_or("creature taming USE binding")?;
    assert_eq!(original_payload, payload);
    assert!(
        matches!(receipt, crate::gameplay_transport::session_ingress::UseReceipt::MountTaming(taming) if taming.has_reserved_subject())
    );
    sqlx::query(
        "ALTER TABLE game_mount_taming_attempts RENAME TO unreadable_mount_taming_attempts",
    )
    .execute(&h.pool)
    .await?;
    let unreadable = owner.recover_pending_use_receipt(&lost).await;
    sqlx::query(
        "ALTER TABLE unreadable_mount_taming_attempts RENAME TO game_mount_taming_attempts",
    )
    .execute(&h.pool)
    .await?;
    assert_eq!(unreadable, None);
    assert!(ingress.pending_reconciliation(original));
    if matches!(case, Cases::CreatureGrace) {
        use crate::gameplay_transport::connection::GraceExpiryResult;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(30), owner.expire_control_loss(lost)).await?,
            GraceExpiryResult::Released,
        );
        let mut runtime = owner.runtime.lock().await;
        assert!(
            runtime.current_live_creature_identity(bear).is_err(),
            "retired session must settle the committed bear removal"
        );
        // Retired references report their mutation lane unavailable. Prove a
        // live replacement can use the position without inheriting the hold.
        let replacement = runtime
            .admit_source_pinned_lab_creature(bear_position, "oteryn:creature.bear", 100)
            .map_err(debug)?;
        assert_ne!(replacement, bear);
        assert!(!runtime.actor_spell_reserved(replacement));
        drop(runtime);
        assert_eq!(h.count("game_mount_taming_attempts").await?, 1);
        return Ok(());
    }
    let (_, reply) = super::super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        original,
        uses::COMMAND_TYPE_USE_INTENT,
        &payload,
        lost.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        uses::decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    assert!(!ingress.pending_reconciliation(original));
    assert!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_identity(bear)
            .is_err()
    );
    assert_eq!(h.count("game_mount_taming_attempts").await?, 1);
    assert_eq!(quantity(h).await?, 19);
    Ok(())
}
