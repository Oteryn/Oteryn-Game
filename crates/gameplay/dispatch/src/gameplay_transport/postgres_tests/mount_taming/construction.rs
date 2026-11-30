//! The key and oil use the current base-map machines.
use super::*;
use crate::domain::appearance::{AccountUnlocks, AppearanceContent, EarnedCosmetics, UnlockFact};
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
    let mut retained = admitted(owner, actor, session)?;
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
        let (results, next) = wire::exchange(owner, retained, &[explicit_target]).await?;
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
        let (results, next) =
            wire::exchange(owner, retained, std::slice::from_ref(&payload)).await?;
        assert_eq!(results, [UseDisposition::Committed], "{}", rule.mount_key);
        retained = next;
        count += 1;
        assert_eq!(quantity(h, &rule.item_key).await?, before - 1);
        let state = owner
            .root
            .read_current_character_appearance_state(
                owner.character,
                owner.holder,
                postgres_fixture::fence(1)?,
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
        let mut replay = retained;
        replay.continuity.next_command_id = command;
        let permit = owner.spell_lane_permit().await.ok_or("test spell lane")?;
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
        let (results, next) = wire::exchange(owner, retained, &[payload]).await?;
        assert_eq!(results, [UseDisposition::RequirementNotMet]);
        retained = next;
        assert_eq!(h.count("game_mount_taming_attempts").await?, count);
        assert_eq!(h.count("game_account_appearance_unlocks").await?, count);
    }
    assert_eq!(count, 2, "all one-item source construction pairs exercised");
    unrelated_object_with_unavailable_receipt(owner, h, retained, index).await
}

async fn unrelated_object_with_unavailable_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    retained: AdmittedSession,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let map = owner.bundle_map().ok_or("machine map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(
        &placement_key(START, 0)
            .ok_or("ground placement")?
            .to_be_bytes(),
    );
    let tool = index
        .definition_ref("Item", "oteryn:item.tibia.i12305", "definition-r1")
        .ok_or("tin key definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(tool),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    // Fail just the taming receipt query in this disposable harness database.
    sqlx::query("ALTER TABLE game_mount_taming_attempts RENAME TO test_hidden_taming_attempts")
        .execute(&h.pool)
        .await?;
    let results = wire::exchange(owner, retained, &[payload.clone(), payload]).await;
    sqlx::query("ALTER TABLE test_hidden_taming_attempts RENAME TO game_mount_taming_attempts")
        .execute(&h.pool)
        .await?;
    assert_eq!(
        results?.0,
        [UseDisposition::Rejected, UseDisposition::Rejected]
    );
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
