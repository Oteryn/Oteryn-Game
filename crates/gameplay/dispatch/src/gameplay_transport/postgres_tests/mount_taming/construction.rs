//! The key and oil use the current base-map machines.
use super::super::house_transfer_fixtures::RecoverySource;
use super::*;
use crate::domain::appearance::{AccountUnlocks, AppearanceContent, EarnedCosmetics, UnlockFact};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::AuthenticatedTransportRefV1;
use crate::gameplay_transport::connection::{ControlLossResult, ControllerBinding, ResumeAttempt};
use crate::map::boot::{BootPins, BundleWorld, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::{TilePos, map_revision};
use crate::map::view::placement_key;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

const TIN_LIZZARD: &str = "oteryn:item.tibia.i12319";
const UNIWHEEL: &str = "oteryn:item.tibia.i12800";
const START: TilePos = TilePos {
    x: 6,
    y: 0,
    floor: -7,
};

pub(super) fn machine_map(
    world: WorldId,
    channel: ChannelId,
    index: &ItemDefinitionIndex,
) -> TestResult<BundleWorld> {
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, bundle) = bundle_with_item_ids(
        (
            TIN_LIZZARD,
            reference(TIN_LIZZARD)
                .ok_or("tin lizzard definition")?
                .get()
                - 1,
        ),
        (
            UNIWHEEL,
            reference(UNIWHEEL).ok_or("uniwheel definition")?.get() - 1,
        ),
    );
    let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
    boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle,
            start: START,
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(|error| debug(error).into())
}

pub(super) async fn run(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let mut retained = admitted(owner, actor, session)?;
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
    let wire_owner = WireOwner {
        owner,
        ledger: true,
        lost_ack: false,
    };
    let lost_ack_owner = WireOwner {
        lost_ack: true,
        ..wire_owner
    };
    let cosmetics = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .and_then(|native| native.cosmetics())
        .ok_or("production cosmetics")?;
    let mut count = 0_i64;
    for rule in crate::content::native_gameplay::mount_taming::rules()
        .iter()
        .filter(|rule| rule.target_item_key.is_some() && rule.single_item_use())
    {
        let pos = match rule.target_item_key.as_deref() {
            Some(TIN_LIZZARD) => START,
            Some(UNIWHEEL) => TilePos { x: 7, ..START },
            target => return Err(format!("unexpected machine {target:?}").into()),
        };
        let map = owner.bundle_map().ok_or("machine map")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(
            &placement_key(pos, 1)
                .ok_or("machine placement")?
                .to_be_bytes(),
        );
        let definition = index
            .definition_ref(
                "Item",
                &rule.item_key,
                index
                    .revision(&rule.item_key)
                    .ok_or("construction revision")?,
            )
            .ok_or("construction ref")?;
        let intent = UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let before = quantity(h, &rule.item_key).await?;
        let (target, entity) = spawn(owner, actor, "oteryn:creature.bear", 1).await?;
        let explicit_target = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: Some(entity),
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let (results, next) = wire::exchange_with(
            &wire_owner,
            retained,
            retained.continuity.next_command_id,
            &[explicit_target],
        )
        .await?;
        assert_eq!(results, [UseDisposition::NothingToUse]);
        retained = next;
        assert_eq!(quantity(h, &rule.item_key).await?, before);
        assert_eq!(h.count("game_mount_taming_attempts").await?, count);
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
        let command = retained.continuity.next_command_id;
        cancel_while_commit_is_blocked(
            owner,
            h,
            actor,
            UseCommand {
                game_session_id: session,
                command_id: command,
                item_fence: retained.item_fence,
            },
            intent,
        )
        .await?;
        assert_eq!(quantity(h, &rule.item_key).await?, before);
        crate::gameplay_transport::mount_taming::test_draw::set(0);
        let replay = retained;
        let (results, lost) = wire::exchange_with(
            &lost_ack_owner,
            retained,
            command,
            std::slice::from_ref(&payload),
        )
        .await?;
        assert!(results.is_empty(), "machine acknowledgement was lost");
        assert!(!owner.states.command_ingress.resumable(&lost));
        count += 1;
        assert_eq!(h.count("game_mount_taming_attempts").await?, count);
        assert_eq!(
            owner.lose_control(lost, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let transport = u8::try_from(count + 1)?;
        let token = RecoverySource::token(transport)?;
        // Hold the lane through reconnect and direct USE replay. Neither needs
        // to wait for an unrelated spell once the machine receipt has committed.
        let permit = owner.optional_spell_lane_permit().await.ok_or("test spell lane")?;
        retained = tokio::time::timeout(
            Duration::from_secs(15),
            owner.resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[transport; 16]).map_err(debug)?,
                last_applied_server_sequence: lost.continuity.server_sequence,
                supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
            }),
        )
        .await
        .map_err(|_| {
            format!(
                "{} resume timed out with the spell lane held",
                rule.mount_key
            )
        })?
        .map_err(|refusal| {
            format!(
                "{} resume with the spell lane held: {refusal:?}",
                rule.mount_key
            )
        })?;
        assert_eq!(retained.continuity.next_command_id, command + 1);
        let (results, next) = wire::exchange_with(
            &wire_owner,
            retained,
            command,
            std::slice::from_ref(&payload),
        )
        .await?;
        assert_eq!(results, [UseDisposition::Committed], "{}", rule.mount_key);
        retained = next;
        assert_eq!(quantity(h, &rule.item_key).await?, before - 1);
        let appearance_fence = crate::gameplay_transport::character_gameplay_fence::current_once(
            owner, session, false,
        )
        .await?
        .ok_or("resumed appearance fence")?;
        assert_eq!(Some(appearance_fence.item_fence()), retained.item_fence);
        let state = owner
            .root
            .read_current_character_appearance_state(
                owner.character,
                owner.holder,
                appearance_fence,
                cosmetics.earned_grant_keys(),
            )
            .await
            .map_err(debug)?;
        assert_eq!(
            EarnedCosmetics {
                content: cosmetics,
                facts: &state.earned
            }
            .mount(&rule.mount_key),
            UnlockFact::Compatible
        );
        // Probe the durable owner with the original intent and ordinal. The
        // transport ledger would answer a duplicate before routing it to USE.
        assert_eq!(
            wire::exchange(owner, replay, std::slice::from_ref(&payload))
                .await?
                .0,
            [UseDisposition::Committed]
        );
        drop(permit);
        let mut quest = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_quest_callback_consumptions IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *quest)
            .await?;
        assert_eq!(
            wire::exchange(owner, replay, std::slice::from_ref(&payload))
                .await?
                .0,
            [UseDisposition::Committed]
        );
        quest.rollback().await?;
        assert_eq!(quantity(h, &rule.item_key).await?, before - 1);
        let (results, next) = wire::exchange_with(
            &wire_owner,
            retained,
            retained.continuity.next_command_id,
            &[payload],
        )
        .await?;
        assert_eq!(results, [UseDisposition::RequirementNotMet]);
        retained = next;
        assert_eq!(h.count("game_mount_taming_attempts").await?, count);
        assert_eq!(h.count("game_account_appearance_unlocks").await?, count);
    }
    assert_eq!(count, 2, "all one-item source construction pairs exercised");
    stale_non_machine_placement(&wire_owner, retained, index).await
}

async fn stale_non_machine_placement(
    wire_owner: &WireOwner<'_, '_, '_, '_>,
    retained: AdmittedSession,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let map = wire_owner.owner.bundle_map().ok_or("machine map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(
        &placement_key(START, 0)
            .ok_or("ground placement")?
            .to_be_bytes(),
    );
    let mut stale_digest = placement.clone();
    stale_digest[0] ^= 1;
    let mut payloads = Vec::new();
    for tool in ["oteryn:item.tibia.i12305", "oteryn:item.tibia.i12801"] {
        let tool = index
            .definition_ref("Item", tool, "definition-r1")
            .ok_or("taming tool")?;
        for target in [
            WorldObjectTarget {
                placement: stale_digest.clone(),
                expected_revision: 0,
            },
            WorldObjectTarget {
                placement: placement.clone(),
                expected_revision: 1,
            },
        ] {
            payloads.push(
                encode_item_use_intent(&UseIntent {
                    target: UseTarget::ItemByDefinition(tool),
                    use_with: None,
                    use_with_map_item: Some(MapUseTarget::Object(target)),
                    use_with_position: None,
                })
                .map_err(debug)?,
            );
        }
    }
    let (results, _) = wire::exchange_with(
        wire_owner,
        retained,
        retained.continuity.next_command_id,
        &payloads,
    )
    .await?;
    assert_eq!(results, vec![UseDisposition::StaleState; payloads.len()]);
    Ok(())
}

async fn cancel_while_commit_is_blocked(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
) -> TestResult {
    let fence = command.item_fence.ok_or("test item fence")?;
    let mut blocker = h.pool.begin().await?;
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:appearance-account:' || account_id::text,0)) \
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *blocker)
    .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let wait_for_commit = async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1 = ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(owner.runtime.try_lock().is_ok());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let runtime_available = tokio::select! {
        result = owner.tame_mount(actor, command, intent, None, None, true) => {
            return Err(format!("machine completed with the grant lock held: {result:?}").into());
        }
        result = tokio::time::timeout(Duration::from_secs(5), wait_for_commit) => result??,
    };
    // select! canceled the real owner while its SQL was blocked. A machine
    // leaves the placement live and must leave the Channel owner current.
    let current = owner.runtime.lock().await.owner_fence().is_ok();
    blocker.rollback().await?;
    assert!(runtime_available, "machine SQL blocked the Channel runtime");
    assert!(current, "canceling machine USE retired the Channel owner");
    Ok(())
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1")
        .bind(key).fetch_one(&h.pool).await?)
}
