use super::fixture::{Harness, debug, id, run};
use crate::content::channel_content_pin::ChannelContentPin;

use super::{Dependencies, TestResult, prepare_current_session};

use crate::foundation::{
    ChannelRuntimeV1, MessageType, MovementLocalPosition, decode_wire_envelope,
};

use crate::gameplay_transport::connection::{AdmittedSession, ConnectionEnd, FirstEntryOutcome};

use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

use std::collections::BTreeMap;

pub(super) async fn use_with_commit_probe<T>(
    use_object: impl Future<Output = TestResult<T>>,
    pause: &(tokio::sync::Notify, tokio::sync::Notify),
    inspect: impl FnOnce(),
) -> TestResult<T> {
    let observer = async {
        tokio::time::timeout(std::time::Duration::from_secs(5), pause.0.notified()).await?;
        inspect();
        pause.1.notify_one();
        Ok(())
    };
    // A missed arrival deadline cancels the USE that would otherwise wait for release.
    let (used, ()) = tokio::try_join!(use_object, observer)?;
    Ok(used)
}

/// Observe the actual PostgreSQL waiter before probing both channel owners.
pub(super) async fn while_blocked<T>(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    lock: &'static str,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    observe_blocked(owner, h, lock, operation, None).await
}

/// Exercise a real movement commit while the encounter writer waits on its table lock.
pub(super) async fn with_moving_bystander<T>(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    lock: &'static str,
    hold_after_unlock: std::time::Duration,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let session = crate::foundation::GameSessionId::decode(&id(211)).map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 300,
                    y: 300,
                    floor: 0,
                },
            )
            .map_err(debug)?;
        actor
    };
    let result =
        observe_blocked(owner, h, lock, operation, Some((actor, hold_after_unlock))).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position()
            .x,
        301
    );
    Ok(result)
}

async fn observe_blocked<T>(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    lock: &'static str,
    operation: impl std::future::Future<Output = TestResult<T>>,
    bystander: Option<(crate::foundation::ExactActorRef, std::time::Duration)>,
) -> TestResult<T> {
    let mut blocker = h.pool.begin().await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let observe = async {
        let waited = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
                ).bind(pid).fetch_one(&h.pool).await?;
                if waiting { return Ok::<_, sqlx::Error>(()); }
                tokio::task::yield_now().await;
            }
        }).await;
        let available =
            owner.runtime.try_lock().is_ok() && owner.states.spell_states.try_lock().is_ok();
        waited??;
        if let Some((actor, hold)) = bystander {
            let mut runtime = owner
                .runtime
                .try_lock()
                .map_err(|_| "runtime held during encounter write")?;
            let context = runtime.encounter_position_context();
            let (carrier, continuity) = runtime.encounter_parts_mut();
            let before = carrier.read_position(continuity, actor.0).map_err(debug)?;
            carrier
                .compare_commit_position(
                    continuity,
                    before,
                    context,
                    crate::domain::carrier_values::LocalPosition {
                        x: 301,
                        y: 300,
                        floor: 0,
                    },
                )
                .map_err(debug)?;
            if hold.is_zero() {
                drop(runtime);
                blocker.rollback().await?;
            } else {
                blocker.rollback().await?;
                tokio::time::sleep(hold).await;
                drop(runtime);
            }
        } else {
            blocker.rollback().await?;
        }
        assert!(
            available,
            "channel owners unavailable while waiting on {lock}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (observed, outcome) = tokio::join!(observe, operation);
    observed?;
    outcome
}

pub(super) fn callback(name: &str) -> TestResult<Callback> {
    let name = if name == super::q115_rookie_fortress_fixtures::NAME {
        super::q115_rookie_fortress_fixtures::CALLBACK
    } else {
        name
    };
    // The Stampede entry is an authored binding of the content catalogue.
    if name == "m01b/asura-palace/s1/entry" || name == super::m01c_stampede_entry_fixtures::CALLBACK
    {
        let label = if name == super::m01c_stampede_entry_fixtures::CALLBACK {
            "content-1"
        } else {
            "asura-dispatch"
        };
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state(label)
            .map_err(debug)?;
        return oteryn_gameplay_quests::quest::world_callbacks::load_for(loaded.catalogue())?
            .into_iter()
            .find(|callback| callback.key.ends_with(name))
            .ok_or_else(|| "authored Asura callback".into());
    }
    if name == "engitem-native-seal-paint"
        || name == super::engitem_seal_paint_lost_ack_fixtures::NAME
    {
        return oteryn_gameplay_quests::quest::ice_islands_seals::callbacks::definition(
            super::engitem_seal_paint_fixtures::SEALS[0],
        )
        .map_err(Into::into);
    }
    if name == "engitem-targuna-selected-tool" {
        return oteryn_gameplay_quests::quest::targuna_ram::callback().map_err(Into::into);
    }
    if name == "triangle-tower-lever" {
        // This source-equivalent adapter is deliberately absent from production:
        // the established Triangle callback owns the physical lever selector.
        let fixtures: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/quest-authoring/samples/qengine-access-test-fixtures.json"
        )))?;
        let row = fixtures["callbacks"]
            .as_array()
            .ok_or("access fixtures")?
            .iter()
            .find(|row| row["key"].as_str().is_some_and(|key| key.ends_with(name)))
            .ok_or("item-cycle fixture")?;
        return Ok(serde_json::from_value(row.clone())?);
    }
    oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .find(|c| c.key.ends_with(name))
        .ok_or_else(|| "callback".into())
}

pub(super) fn local(p: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(p.x),
        y: i32::from(p.y),
        floor: -i16::from(p.floor),
    }
}

pub(super) async fn offering(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
) -> TestResult {
    input_item(owner, fence, offering, n, false).await
}

pub(super) const fn input_item_transfer_ordinal(n: u64) -> u64 {
    1000 + n * 10
}

pub(super) async fn input_item(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    carried: bool,
) -> TestResult {
    input_item_with_transfer_ordinal(
        owner,
        fence,
        offering,
        n,
        carried,
        input_item_transfer_ordinal(n),
    )
    .await
}

pub(super) async fn input_item_with_transfer_ordinal(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    carried: bool,
    transfer_ordinal: u64,
) -> TestResult {
    input_item_with_revision(
        owner,
        fence,
        offering,
        n,
        carried,
        transfer_ordinal,
        "definition-r1",
    )
    .await
}

pub(super) async fn input_item_with_revision(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    carried: bool,
    transfer_ordinal: u64,
    revision_ref: &str,
) -> TestResult {
    input_item_seed(
        owner,
        fence,
        offering,
        n,
        carried,
        transfer_ordinal,
        revision_ref,
        None,
    )
    .await
}

pub(super) async fn input_item_on_live_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    budget: &crate::gameplay_transport::AdmissionRetryBudget<'_>,
) -> TestResult {
    input_item_seed(
        owner,
        fence,
        offering,
        n,
        true,
        input_item_transfer_ordinal(n),
        "definition-r1",
        Some(budget),
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "preserve the seed's exact custody and occurrence inputs"
)]
async fn input_item_seed(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    carried: bool,
    transfer_ordinal: u64,
    revision_ref: &str,
    budget: Option<&crate::gameplay_transport::AdmissionRetryBudget<'_>>,
) -> TestResult {
    use crate::durability::{
        DurabilityError,
        item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest},
        item_mint::{
            GroundPlacement, ItemMintCause, ItemMintError, ItemMintOutcome, ItemMintRequest,
            TypedDefinitionRef,
        },
        item_transfer::{
            ItemTransferDestination, ItemTransferError, ItemTransferOutcome, ItemTransferRefusal,
            ItemTransferRequest,
        },
    };
    use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: offering.item.clone(),
        revision_ref: revision_ref.into(),
    };
    let facts = generation_item_facts(native, &definition)
        .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    let map = owner.bundle_map().ok_or("map")?;
    let (digest, frame) = {
        let r = owner.runtime.lock().await;
        (
            r.content_pin().server_artifact_digest(),
            r.content_pin().frame_binding_digest(),
        )
    };
    let revision = format!(
        "sha256:{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let request = ItemMintRequest {
        cause: ItemMintCause::for_test(
            owner.world_id,
            owner.channel_id,
            fence.scope_ownership_generation,
            1,
            n,
            TypedDefinitionRef {
                family: "LootTable".into(),
                production_key: "fixture:quest-callbacks".into(),
                revision_ref: "definition-r1".into(),
            },
            "fixture:quest-callbacks".into(),
            0,
        ),
        item: definition,
        quantity: u32::from(offering.count),
        ground: GroundPlacement {
            spatial_position: crate::durability::map_item_mint_audit::map_item_spatial_position(
                offering.position.x,
                offering.position.y,
                offering.position.floor,
            ),
            corpse_ref: id(3).to_vec(),
            map_revision: crate::map::overlay::map_revision(map.overlay.base()),
            content_revision: revision.clone(),
            native_room_placement_context: frame.to_vec(),
        },
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    };
    let mut candidate = loop {
        let freeze = owner
            .root
            .freeze_item_mint(owner.character, owner.holder, request.clone());
        let attempt = match budget {
            Some(budget) => crate::durability::with_holder_deadline(budget.deadline, freeze).await,
            None => freeze.await,
        };
        // A refused checkout did not issue the reservation. Keep the same cause
        // and wait for the holder without replaying any item write.
        match (&attempt, budget) {
            (Err(ItemMintError::Unavailable(error)), Some(budget))
                if error.is_holder_unavailable()
                    && budget
                        .retries_unavailable(
                            crate::gameplay_transport::AdmissionRefusal::Unavailable,
                        )
                        .await => {}
            _ => break attempt,
        }
    }
    .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let mut minted = owner
        .root
        .commit_item_mint(&permit, owner.character, owner.holder, &mut candidate)
        .await;
    // A lost answer is settled by the same candidate: its receipt says whether it committed.
    if let Err(ItemMintError::Unavailable(
        crate::durability::DurabilityError::CommitOutcomeUnknown,
    )) = minted
    {
        owner.root.await_ready().await?;
        minted = owner
            .root
            .commit_item_mint(&permit, owner.character, owner.holder, &mut candidate)
            .await;
    }
    let (ItemMintOutcome::Committed(item) | ItemMintOutcome::AlreadyCommitted(item)) =
        minted.map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?
    else {
        return Err("mint".into());
    };
    let command = |offset| -> TestResult<_> {
        Ok(crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(transfer_ordinal + offset)
                .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?,
        ))
    };
    let request = |backpack: &TypedDefinitionRef| -> TestResult<_> {
        Ok(ItemTransferRequest {
            weight_generation_digest: native.source_digest(),
            command: command(0)?,
            source_item_instance_id: item.item_instance_id,
            destination: ItemTransferDestination::MainBackpack,
            item: facts.clone(),
            backpack: Some(
                generation_item_facts(native, backpack)
                    .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?,
            ),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
        })
    };
    let weights = NativeItemWeights(native);
    let freeze = async |request: ItemTransferRequest| {
        owner
            .root
            .freeze_item_transfer(owner.character, owner.holder, fence, request, &weights)
            .await
    };
    let standard = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i2854".into(),
        revision_ref: "definition-r1".into(),
    };
    let mut transfer = match freeze(request(&standard)?).await {
        // The Character wears another main backpack: freeze with that definition.
        Err(ItemTransferError::Refused(ItemTransferRefusal::DefinitionMismatch)) => {
            let worn = owner
                .root
                .read_character_backpack(owner.character, fence.character_id)
                .await
                .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?
                .ok_or("main backpack")?;
            freeze(request(&worn.backpack.definition)?).await
        }
        outcome => outcome,
    }
    .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    let commit = async |transfer: &mut _| {
        owner
            .root
            .commit_item_transfer(
                &permit,
                owner.character,
                owner.holder,
                fence,
                transfer,
                &weights,
            )
            .await
    };
    let transfer_outcome = match commit(&mut transfer).await {
        Err(ItemTransferError::Unavailable(DurabilityError::CommitOutcomeUnknown)) => {
            owner.root.await_ready().await?;
            match owner
                .root
                .read_item_transfer_receipt(owner.character, fence.character_id, command(0)?)
                .await
            {
                Ok(Some(receipt)) => Ok(ItemTransferOutcome::AlreadyCommitted(receipt)),
                Ok(None) => commit(&mut transfer).await,
                Err(error) => Err(error),
            }
        }
        outcome => outcome,
    }
    .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    if carried {
        return Ok(());
    }
    let (ItemTransferOutcome::Committed(receipt) | ItemTransferOutcome::AlreadyCommitted(receipt)) =
        transfer_outcome;
    // A full stack merge retires the mint. Drop just the newly added units
    // from the receiver and any remainder that still has the original identity.
    let merged = receipt.receiver.map(|receiver| {
        (
            receiver.item_instance_id,
            Some(receiver.quantity_after - receiver.quantity_before),
        )
    });
    let remainder = (receipt.source_quantity_after != 0).then_some((item.item_instance_id, None));
    let ground = LoopGround {
        spatial_position: crate::durability::map_item_mint_audit::map_item_spatial_position(
            offering.position.x,
            offering.position.y,
            offering.position.floor,
        ),
        map_revision: crate::map::overlay::map_revision(map.overlay.base()),
        content_revision: revision,
        placement_context: frame.to_vec(),
    };
    for (index, (item, count)) in merged.into_iter().chain(remainder).enumerate() {
        let moved = owner
            .root
            .commit_item_loop_move(
                &permit,
                owner.character,
                owner.holder,
                &fence,
                command(u64::try_from(index)? + 1)?,
                &NativeItemWeights(native),
                LoopMoveRequest {
                    item,
                    count,
                    pickup_cell: None,
                    destination: LoopDestination::Ground(ground.clone()),
                },
            )
            .await
            .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
        assert!(moved.is_ok(), "drop {}: {moved:?}", offering.item);
    }
    Ok(())
}

pub(super) fn world(
    callback: &Callback,
    trigger: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_ordinal(
        callback,
        trigger,
        callback
            .selector
            .appearance
            .unwrap_or(if callback.key.ends_with("deeper-fibula-well") {
                if trigger.x == 32171 { 1930 } else { 1931 }
            } else {
                100
            }),
        1,
    )
}

pub(super) fn world_ordinal(
    callback: &Callback,
    trigger: Position,
    appearance: u16,
    ordinal: u8,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_with_extra(callback, trigger, appearance, ordinal, &[], &[], None)
}

pub(super) fn world_with_extra(
    callback: &Callback,
    trigger: Position,
    appearance: u16,
    ordinal: u8,
    objects: &[(Position, u16)],
    appearances: &[u16],
    native_items: Option<(
        &crate::content::native_gameplay::NativeGameplayState,
        &[(Position, u32)],
    )>,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_cells(
        callback,
        trigger,
        appearance,
        ordinal,
        objects,
        appearances,
        native_items,
        &[],
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "combines existing object and native item fixtures with explicit extra cells"
)]
pub(super) fn world_cells(
    callback: &Callback,
    trigger: Position,
    appearance: u16,
    ordinal: u8,
    objects: &[(Position, u16)],
    appearances: &[u16],
    native_items: Option<(
        &crate::content::native_gameplay::NativeGameplayState,
        &[(Position, u32)],
    )>,
    extra: &[Position],
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    let distinct_seals = matches!(
        callback.native_rule,
        Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::IceSealPaint { seal: 122 })
    );
    if callback
        .key
        .ends_with(super::serpentine_tower_fixtures::NAME)
    {
        // Scene evacuation requires source-aware tile facts at its landings.
        data.manifest.palette[0].key = "oteryn:terrain.tibia.i423".into();
    } else if callback.key == oteryn_gameplay_quests::quest::targuna_ram::KEY
        // The hatch raid places only on ground with a known source item.
        || callback.key.contains("/spring_into_life/")
    {
        data.manifest.palette[0].key = "oteryn:terrain.tibia.i4515".into();
    } else if distinct_seals {
        data.manifest.palette[0].key = "oteryn:terrain.tibia.i6685".into();
        data.manifest.palette[0]
            .terrain
            .as_mut()
            .ok_or("seal ground terrain")?
            .ground_speed = Some(100);
    }
    let mut cells = BTreeMap::new();
    for x in trigger.x - 2..=trigger.x + 8 {
        for y in trigger.y - 1..=trigger.y + 1 {
            cells.insert((trigger.floor, x, y), Vec::new());
        }
    }
    if callback
        .key
        .starts_with("oteryn:quest-callback/unnatural-selection-dance-")
    {
        for (x, y, floor) in oteryn_gameplay_quests::quest::unnatural_selection::TILES {
            cells.entry((floor, x, y)).or_default();
        }
    }
    for position in callback
        .passages
        .iter()
        .map(|p| p.position)
        .chain(callback.offerings.iter().map(|p| p.position))
        .chain(callback.teleport)
        .chain(
            callback
                .remote_teleport
                .iter()
                .flat_map(|remote| [remote.position, remote.destination]),
        )
    {
        cells
            .entry((position.floor, position.x, position.y))
            .or_default();
    }
    if callback.key.contains("devil-helmet-sewer-use") && !callback.key.ends_with("blocked") {
        cells.entry((-15, 32482, 32170)).or_default();
    }
    for passage in &callback.passages {
        if passage.replacement == Some(7767) {
            let p = passage.position;
            cells.entry((p.floor, p.x, p.y - 1)).or_default();
            cells.entry((p.floor - 1, p.x, p.y)).or_default();
        }
    }
    let mut effect_positions = extra.to_vec();
    if callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE {
        effect_positions.push(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION);
        effect_positions.extend(
            oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITION_POSITIONS
                .into_iter()
                .map(|(x, y)| Position { x, y, floor: -9 }),
        );
    }
    if let Some(pair) = &callback.effects.portals {
        for portal in &pair.portals {
            effect_positions.extend([portal.position, portal.destination]);
        }
    }
    if let Some(cycle) = &callback.effects.item_cycle {
        effect_positions.push(cycle.position);
    }
    if let Some(encounter) = &callback.effects.encounter {
        for player in &encounter.players {
            effect_positions.extend([player.from, player.to]);
        }
        effect_positions.extend(encounter.monsters.iter().map(|m| m.position));
    }
    for p in effect_positions {
        for x in p.x - 1..=p.x + 1 {
            for y in p.y - 1..=p.y + 1 {
                cells.entry((p.floor, x, y)).or_default();
            }
        }
    }
    let appearance = callback
        .selector
        .appearance
        .or_else(|| distinct_seals.then_some(7178))
        .unwrap_or(appearance);
    if callback.key == "oteryn:quest-callback/l6-carried-step-fixture"
        && let Some(recipe) = oteryn_gameplay_quests::quest::carried_step::recipes()
            .iter()
            .find(|recipe| Some(recipe.unique) == callback.selector.unique)
    {
        for p in [recipe.success, recipe.missing] {
            cells.entry((p.floor, p.x, p.y)).or_default();
        }
    }
    if let Some(presence) = &callback.effects.item_presence {
        let p = presence.position;
        cells.entry((p.floor, p.x, p.y)).or_default();
        cells.entry((p.floor + 1, p.x, p.y + 1)).or_default();
    }
    data.manifest.palette.push(bundle::PaletteEntry {
        key: format!("oteryn:terrain.tibia.i{appearance}"),
        family: bundle::Family::Terrain,
        id: 1,
        terrain: Some(bundle::Terrain {
            kind: bundle::TerrainKind::Common,
            walkable: None,
            ground_speed: None,
            blocks_projectile: None,
        }),
    });
    if let Some(remote) = &callback.remote_teleport {
        let palette = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key: format!("oteryn:terrain.tibia.i{}", remote.appearance),
            family: bundle::Family::Terrain,
            id: palette,
            terrain: Some(bundle::Terrain {
                blocks_projectile: None,
                kind: bundle::TerrainKind::Common,
                walkable: None,
                ground_speed: None,
            }),
        });
        cells
            .entry((remote.position.floor, remote.position.x, remote.position.y))
            .or_default()
            .push(sector::Item {
                palette,
                depth: 0,
                attrs: Default::default(),
            });
    }
    if let Some(appearance) = callback
        .item_on_target
        .as_ref()
        .and_then(|i| i.target_replacement)
    {
        data.manifest.palette.push(bundle::PaletteEntry {
            key: format!("oteryn:terrain.tibia.i{appearance}"),
            family: bundle::Family::Terrain,
            id: u32::try_from(data.manifest.palette.len())?,
            terrain: Some(bundle::Terrain {
                kind: bundle::TerrainKind::Common,
                walkable: None,
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
    }
    for _ in 1..ordinal {
        cells
            .entry((trigger.floor, trigger.x, trigger.y))
            .or_default()
            .push(sector::Item {
                palette: 0,
                depth: 0,
                attrs: Default::default(),
            });
    }
    if callback
        .key
        .starts_with(oteryn_gameplay_quests::quest::ice_seal_paint::PREFIX)
    {
        let middle = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key: "oteryn:terrain.tibia.i4734".into(),
            family: bundle::Family::Terrain,
            id: middle,
            terrain: Some(bundle::Terrain {
                kind: bundle::TerrainKind::Common,
                walkable: None,
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
        cells
            .entry((trigger.floor, trigger.x, trigger.y))
            .or_default()
            .push(sector::Item {
                palette: middle,
                depth: 0,
                attrs: Default::default(),
            });
    }
    if distinct_seals {
        let start = super::engitem_seal_paint_fixtures::START;
        for border in [4726, 4733] {
            let palette = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{border}"),
                family: bundle::Family::Terrain,
                id: palette,
                terrain: Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Border,
                    walkable: Some(true),
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            });
            cells
                .entry((start.floor, start.x, start.y))
                .or_default()
                .push(sector::Item {
                    palette,
                    depth: 0,
                    attrs: Default::default(),
                });
        }
        // The three adjacent B3 roots retain their individual border and ordinal.
        for (seal, border) in [(120, 4734), (121, 4736), (122, 4737)] {
            let target = oteryn_gameplay_quests::quest::ice_islands_seals::targets::target(seal)
                .ok_or("native seal")?;
            assert_eq!(target.ordinal, 2);
            let (x, y, floor) = target.position;
            let middle = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{border}"),
                family: bundle::Family::Terrain,
                id: middle,
                terrain: Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Border,
                    walkable: Some(true),
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            });
            let items = cells.entry((floor, x, y)).or_default();
            items.push(sector::Item {
                palette: middle,
                depth: 0,
                attrs: Default::default(),
            });
            if (floor, x, y) != (trigger.floor, trigger.x, trigger.y) {
                items.push(sector::Item {
                    palette: 1,
                    depth: 0,
                    attrs: Default::default(),
                });
            }
        }
    }
    if callback.key == oteryn_gameplay_quests::quest::targuna_ram::KEY {
        // B3 (31926,31896,7): ground 4515, border 5485, Ram 53439.
        // Keep the source selector's ordinal 2 without a legacy fallback.
        let middle = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key: "oteryn:terrain.tibia.i5485".into(),
            family: bundle::Family::Terrain,
            id: middle,
            terrain: Some(bundle::Terrain {
                kind: bundle::TerrainKind::Border,
                walkable: Some(true),
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
        cells
            .entry((trigger.floor, trigger.x, trigger.y))
            .or_default()
            .push(sector::Item {
                palette: middle,
                depth: 0,
                attrs: Default::default(),
            });
    }
    cells
        .entry((trigger.floor, trigger.x, trigger.y))
        .or_default()
        .push(sector::Item {
            palette: 1,
            depth: 0,
            attrs: sector::Attrs {
                // The source plate starts without its startup UID in the binary map.
                // Require the production source-binding projection instead of seeding it.
                unique: if callback.key.ends_with("/thais-lighthouse-plate")
                    || callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE
                {
                    None
                } else {
                    callback.selector.unique
                },
                action: if callback.key.ends_with("deeper-fibula-well") {
                    None
                } else {
                    callback.selector.action
                },
                ..Default::default()
            },
        });
    if callback.key == oteryn_gameplay_quests::quest::dreamer_death_ring::RESET {
        // Synthetic literal UID2244; no production-map position correspondence is claimed.
        cells
            .entry((trigger.floor, trigger.x - 1, trigger.y + 1))
            .or_default()
            .push(sector::Item {
                palette: 1,
                depth: 0,
                attrs: sector::Attrs {
                    unique: Some(2244),
                    ..Default::default()
                },
            });
    }
    if callback
        .key
        .starts_with("oteryn:quest-callback/unnatural-selection-dance-")
    {
        for (x, y, floor) in oteryn_gameplay_quests::quest::unnatural_selection::TILES {
            if (x, y, floor) == (trigger.x, trigger.y, trigger.floor) {
                continue;
            }
            cells.entry((floor, x, y)).or_default().push(sector::Item {
                palette: 1,
                depth: 0,
                attrs: sector::Attrs {
                    action: callback.selector.action,
                    ..Default::default()
                },
            });
        }
    }
    if callback.key == "oteryn:quest-callback/l6-shared-gate-fixture" {
        let (action, _, _) =
            super::l6_shared_gates_fixtures::spec(callback.selector.unique.ok_or("gate UID")?)?;
        for x in trigger.x - 2..=trigger.x + 18 {
            for y in trigger.y - 1..=trigger.y + 1 {
                cells.entry((trigger.floor, x, y)).or_default();
            }
        }
        let off = u32::try_from(data.manifest.palette.len())?;
        for appearance in [2772, 2773] {
            let index = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{appearance}"),
                family: bundle::Family::Terrain,
                id: index,
                terrain: Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            });
        }
        for n in 0..8 {
            cells
                .entry((trigger.floor, trigger.x + 1 + 2 * n, trigger.y + 1))
                .or_default()
                .push(sector::Item {
                    palette: off,
                    depth: 0,
                    attrs: sector::Attrs {
                        action: Some(action),
                        ..Default::default()
                    },
                });
        }
    }
    if callback.key == "oteryn:quest-callback/l6-instrument-fixture" {
        // A bounded open-room fixture retains the actual B3 instrument positions.
        // It qualifies the selector and transaction, not the tomb's collision path.
        for x in 33186..=33193 {
            for y in 32659..=32670 {
                cells.entry((-15, x, y)).or_default();
            }
        }
        for (appearance, position) in super::l6_ancient_tombs_fixtures::INSTRUMENTS
            .into_iter()
            .skip(1)
        {
            let palette = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{appearance}"),
                family: bundle::Family::Terrain,
                id: palette,
                terrain: Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            });
            cells
                .entry((position.floor, position.x, position.y))
                .or_default()
                .push(sector::Item {
                    palette,
                    depth: 0,
                    attrs: Default::default(),
                });
        }
    }
    if callback.key == "oteryn:quest-callback/monk-guidance" {
        for shrine in oteryn_gameplay_quests::quest::world_callbacks::load()?
            .into_iter()
            .filter(|c| c.monk_reward.is_some() && c.key != callback.key)
        {
            let p = shrine.selector.position.ok_or("shrine position")?;
            for x in p.x - 2..=p.x + 1 {
                for y in p.y - 1..=p.y + 1 {
                    cells.entry((p.floor, x, y)).or_default();
                }
            }
            cells
                .entry((p.floor, p.x, p.y))
                .or_default()
                .push(sector::Item {
                    palette: 1,
                    depth: 0,
                    attrs: Default::default(),
                });
        }
    }
    if let Some(pair) = callback.lever {
        for appearance in pair {
            let key = format!("oteryn:terrain.tibia.i{appearance}");
            if !data.manifest.palette.iter().any(|p| p.key == key) {
                let id = u32::try_from(data.manifest.palette.len())?;
                data.manifest.palette.push(bundle::PaletteEntry {
                    key,
                    family: bundle::Family::Terrain,
                    id,
                    terrain: Some(bundle::Terrain {
                        kind: bundle::TerrainKind::Common,
                        walkable: None,
                        ground_speed: None,
                        blocks_projectile: None,
                    }),
                });
            }
        }
    }
    for passage in &callback.passages {
        let appearance_key = format!("oteryn:terrain.tibia.i{}", passage.appearance);
        let index = if let Some(i) = data
            .manifest
            .palette
            .iter()
            .position(|p| p.key == appearance_key)
        {
            u32::try_from(i)?
        } else {
            let index = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: appearance_key,
                family: bundle::Family::Terrain,
                id: index,
                terrain: Some(bundle::Terrain {
                    kind: if callback.key == "oteryn:quest-callback/questpc7-formal-display"
                        && passage.appearance == 464
                    {
                        bundle::TerrainKind::Ground
                    } else if callback.key.starts_with("fixture:devil-helmet-sewer") {
                        bundle::TerrainKind::Common
                    } else {
                        bundle::TerrainKind::Wall
                    },
                    walkable: (callback.key == "oteryn:quest-callback/questpc7-formal-display"
                        && passage.appearance == 464)
                        .then_some(true),
                    ground_speed: (callback.key == "oteryn:quest-callback/questpc7-formal-display"
                        && passage.appearance == 464)
                        .then_some(150),
                    blocks_projectile: None,
                }),
            });
            index
        };
        if let Some(replacement) = passage.replacement.or(passage.create_on_close) {
            let replacement_key = format!("oteryn:terrain.tibia.i{replacement}");
            if !data
                .manifest
                .palette
                .iter()
                .any(|p| p.key == replacement_key)
            {
                let id = u32::try_from(data.manifest.palette.len())?;
                data.manifest.palette.push(bundle::PaletteEntry {
                    key: replacement_key,
                    family: bundle::Family::Terrain,
                    id,
                    terrain: Some(bundle::Terrain {
                        kind: if passage.create_on_close.is_some() {
                            bundle::TerrainKind::Wall
                        } else {
                            bundle::TerrainKind::Ground
                        },
                        walkable: if passage.create_on_close.is_some() {
                            None
                        } else {
                            Some(true)
                        },
                        ground_speed: if passage.create_on_close.is_some() {
                            None
                        } else {
                            Some(150)
                        },
                        blocks_projectile: None,
                    }),
                });
            }
        }
        // The source creates this sewer on StepIn; initially only its served
        // definition and destination tile exist, with no physical sewer item.
        if callback.key.starts_with("fixture:devil-helmet-sewer")
            && !callback.key.ends_with("existing")
        {
            continue;
        }
        cells
            .entry((
                passage.position.floor,
                passage.position.x,
                passage.position.y,
            ))
            .or_default()
            .push(sector::Item {
                palette: index,
                depth: 0,
                attrs: Default::default(),
            });
    }
    let mut effect_appearances = Vec::new();
    effect_appearances.extend(callback.effects.transform);
    if callback.effects.transform.is_some() {
        effect_appearances.extend([430, 431]);
    }
    if let Some(pair) = &callback.effects.portals {
        effect_appearances.push(pair.appearance);
    }
    if let Some(presence) = &callback.effects.item_presence {
        effect_appearances.push(presence.appearance);
    }
    if let Some(cycle) = &callback.effects.item_cycle {
        effect_appearances.extend([cycle.remove, cycle.create]);
    }
    for appearance in effect_appearances {
        let key = format!("oteryn:terrain.tibia.i{appearance}");
        if data.manifest.palette.iter().any(|entry| entry.key == key) {
            continue;
        }
        let id = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key,
            family: bundle::Family::Terrain,
            id,
            terrain: Some(bundle::Terrain {
                kind: if [1270, 1025].contains(&appearance) {
                    bundle::TerrainKind::Wall
                } else {
                    bundle::TerrainKind::Common
                },
                walkable: None,
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
    }
    if let Some(cycle) = &callback.effects.item_cycle {
        let index = data
            .manifest
            .palette
            .iter()
            .position(|p| p.key == format!("oteryn:terrain.tibia.i{}", cycle.remove))
            .ok_or("cycle palette")?;
        let p = cycle.position;
        cells
            .entry((p.floor, p.x, p.y))
            .or_default()
            .push(sector::Item {
                palette: u32::try_from(index)?,
                depth: 0,
                attrs: Default::default(),
            });
    }
    if callback.key == "oteryn:quest-callback/triangle-tower-lever" {
        // Preserve the native basement exit rather than authoring a second callback.
        let region = oteryn_world_bundle_compiler::b3::decode_region(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z08-x127-y125.b3"
            )),
            bundle::TILE_LIMITS,
            &mut sector::Budget {
                tiles: 65536,
                entries: 1_000_000,
            },
        )?;
        let source = region
            .sectors
            .iter()
            .flat_map(|(_, _, tiles)| tiles)
            .find(|t| t.x == 32566 && t.y == 32120)
            .ok_or("basement exit")?;
        let item = source
            .items
            .iter()
            .find(|i| i.depth == 0 && i.attrs.teleport.is_some())
            .ok_or("native exit teleport")?;
        let destination = item.attrs.teleport.ok_or("destination")?;
        assert_eq!(destination, (32569, 32110, 7));
        let palette = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key: "oteryn:terrain.tibia.i1949".into(),
            family: bundle::Family::Terrain,
            id: palette,
            terrain: Some(bundle::Terrain {
                kind: bundle::TerrainKind::Common,
                walkable: None,
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
        cells
            .entry((-8, 32566, 32120))
            .or_default()
            .push(sector::Item {
                palette,
                depth: 0,
                attrs: {
                    let mut attrs = item.attrs.clone();
                    // B3 stores legacy z; bundles store the native signed floor byte.
                    attrs.teleport = Some((
                        destination.0,
                        destination.1,
                        (-i8::try_from(destination.2)?) as u8,
                    ));
                    attrs
                },
            });
        cells.entry((-8, 32565, 32120)).or_default();
        cells
            .entry((-i8::try_from(destination.2)?, destination.0, destination.1))
            .or_default();
    }
    // Explicit test objects add physical hit targets, without inventing donor attributes.
    // Existing callers retain the original blocked-passage fixture behavior.
    for appearance in objects
        .iter()
        .map(|(_, id)| *id)
        .chain(appearances.iter().copied())
    {
        let key = format!("oteryn:terrain.tibia.i{appearance}");
        if !data.manifest.palette.iter().any(|entry| entry.key == key) {
            let id = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key,
                family: bundle::Family::Terrain,
                id,
                terrain: Some(bundle::Terrain {
                    blocks_projectile: None,
                    kind: bundle::TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                }),
            });
        }
    }
    for (position, appearance) in objects {
        let key = format!("oteryn:terrain.tibia.i{appearance}");
        let palette = u32::try_from(
            data.manifest
                .palette
                .iter()
                .position(|entry| entry.key == key)
                .ok_or("palette")?,
        )?;
        let entries = cells
            .entry((position.floor, position.x, position.y))
            .or_default();
        if !entries.iter().any(|entry| entry.palette == palette) {
            entries.push(sector::Item {
                palette,
                depth: 0,
                attrs: Default::default(),
            });
        }
    }
    if let Some((native, items)) = native_items {
        for (position, source_id) in items {
            let key = format!("oteryn:item.tibia.i{source_id}");
            let reference = native
                .item_index()
                .and_then(|index| index.definition_ref("Item", &key, "definition-r1"))
                .ok_or("admitted native map item")?;
            let palette = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key,
                family: bundle::Family::Item,
                id: reference.get() - 1,
                terrain: None,
            });
            cells
                .entry((position.floor, position.x, position.y))
                .or_default()
                .push(sector::Item {
                    palette,
                    depth: 0,
                    attrs: sector::Attrs {
                        count: Some(0),
                        ..Default::default()
                    }
                    .with_legacy_default_item_count(),
                });
        }
    }
    let floors: std::collections::BTreeSet<_> = cells.keys().map(|(f, _, _)| *f).collect();
    data.manifest.world = bundle::Extent {
        min_x: cells.keys().map(|(_, x, _)| *x).min().ok_or("min")?,
        min_y: cells.keys().map(|(_, _, y)| *y).min().ok_or("min")?,
        max_x: cells.keys().map(|(_, x, _)| *x).max().ok_or("max")? + 1,
        max_y: cells.keys().map(|(_, _, y)| *y).max().ok_or("max")? + 1,
        floors: floors.into_iter().collect(),
    };
    let mut sectors: BTreeMap<(i8, u16, u16), Vec<sector::Tile>> = BTreeMap::new();
    for ((floor, x, y), mut items) in cells {
        items.insert(
            0,
            sector::Item {
                palette: 0,
                depth: 0,
                attrs: Default::default(),
            },
        );
        sectors
            .entry((floor, x / 32, y / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: vec![],
                items,
            });
    }
    let mut sectors = sectors
        .into_iter()
        .map(|((floor, sx, sy), mut tiles)| {
            tiles.sort_by_key(|t| (t.y, t.x));
            bundle::Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect::<Vec<_>>();
    sectors.sort_by_key(bundle::order);
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: if distinct_seals {
                let start = super::engitem_seal_paint_fixtures::START;
                crate::map::overlay::TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                }
            } else {
                crate::map::overlay::TilePos {
                    x: trigger.x - 1,
                    y: trigger.y,
                    floor: trigger.floor,
                }
            },
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            let (native, _) = native_items?;
            if callback.effects.timed_item_placement.is_some() {
                return crate::map::boot::native_item_definition(Some(native), key);
            }
            Some(crate::map::facts::ItemDefinition {
                reference: native
                    .item_index()?
                    .definition_ref("Item", key, "definition-r1")?,
                solid: Some(key == "oteryn:item.tibia.i2184"),
                blocks_projectile: false,
                pickupable: !matches!(
                    key,
                    "oteryn:item.tibia.i2184"
                        | "oteryn:item.tibia.i42075"
                        | "oteryn:item.tibia.i39949"
                ),
                door: false,
            })
        },
    )
    .map_err(debug)
}

// Construct the whole connection future outside the shared quest scenario's poll frame.
#[inline(never)]
pub(super) fn boxed_quest_connection<'wire>(
    server: &'wire mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    admitted: AdmittedSession,
    owner: &'wire crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> std::pin::Pin<
    Box<
        impl std::future::Future<Output = crate::gameplay_transport::connection::ConnectionEnd> + 'wire,
    >,
> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};

    Box::pin(serve_admitted(server, admitted, owner, IDLE_LIVENESS))
}

pub(super) async fn wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    wire_with_achievement_status(owner, admitted, id, kind, payload, None).await
}

pub(super) async fn wire_with_achievement_status(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    expected: Option<&'static str>,
) -> TestResult<Vec<u8>> {
    wire_with_server(owner, admitted, id, kind, payload, expected, |server| {
        server
    })
    .await
}

/// Drive the original wire after this fixture's post-snapshot holder is ready.
pub(super) async fn wire_when_ready(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    wire_with_server(owner, admitted, id, kind, payload, None, |server| {
        super::wire_ready_fixtures::ready_input(server, owner.root)
    })
    .await
}

#[derive(Debug)]
pub(super) struct NoCommandResult {
    id: u64,
    kind: u32,
    pub(super) end: ConnectionEnd,
}

impl std::fmt::Display for NoCommandResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "quest wire command={} type={} end={:?}: no command result",
            self.id, self.kind, self.end,
        )
    }
}

impl std::error::Error for NoCommandResult {}

async fn wire_with_server<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    expected: Option<&'static str>,
    serve_on: impl FnOnce(tokio::io::DuplexStream) -> S,
) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::tutorial_notices::{
        STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice, decode_tutorial_notice,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    // Keep the transport alive while a paced command is buffered. Closing its write half
    // before the result correctly disconnects a real client before the queued step runs.
    let receiving = async move {
        let mut result = None;
        let mut status_seen = false;
        loop {
            let mut prefix = [0; 4];
            if client.read(&mut prefix[..1]).await? == 0 {
                break;
            }
            client.read_exact(&mut prefix[1..]).await?;
            let mut frame = vec![0; u32::from_be_bytes(prefix) as usize];
            client.read_exact(&mut frame).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(command.command_id, id);
                result = Some(command.payload.to_vec());
                client.shutdown().await?;
            } else if envelope.message_type() == MessageType::ProtocolError
                && kind == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
            {
                // A stale targeted USE is answered by the map resync control, not by a result
                // (serve/command.rs). The session reads it as StaleState (command_result.rs).
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(error.related_command_id, id, "protocol error {error:?}");
                assert_eq!(
                    error.error_code,
                    crate::foundation::FoundationProtocolError::StateRevisionMismatch.code()
                );
                assert_eq!(
                    error.disposition,
                    oteryn_protocol_oteryn::ProtocolDisposition::ResyncRequired
                );
                result = Some(
                    oteryn_protocol_oteryn::world_object::encode_use_result(
                        UseDisposition::StaleState,
                    )
                    .map_err(debug)?,
                );
                client.shutdown().await?;
            } else if let Some(expected) = expected
                && result.is_some()
                && envelope.message_type() == MessageType::StateDelta
            {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_TUTORIAL_NOTICES
                    && let TutorialNotice::StatusText(text) =
                        decode_tutorial_notice(delta.payload).map_err(debug)?
                    && text.starts_with("Congratulations! You earned the achievement ")
                {
                    assert!(!status_seen, "the award emits one status line");
                    assert_eq!(text, expected);
                    status_seen = true;
                }
            }
        }
        assert!(
            expected.is_none() || status_seen,
            "achievement status was not delivered"
        );
        Ok(result)
    };
    let reader = tokio::spawn(async move {
        let result: TestResult<Option<Vec<u8>>> = receiving.await;
        result.map_err(|error| error.to_string())
    });
    let mut server = serve_on(server);
    let end = boxed_quest_connection(&mut server, *admitted, owner).await;
    if let ConnectionEnd::AdmittedThenClosed(_, error) = &end {
        eprintln!("quest wire connection closed: {error:?}");
    }
    drop(server);
    let result = reader.await?;
    if let ConnectionEnd::AdmittedThenDisconnected(a) | ConnectionEnd::AdmittedThenClosed(a, _) =
        end
    {
        *admitted = a;
    }
    match result {
        Ok(Some(payload)) => Ok(payload),
        Ok(None) => Err(NoCommandResult { id, kind, end }.into()),
        Err(error) => {
            Err(format!("quest wire command={id} type={kind} end={end:?}: {error}").into())
        }
    }
}

pub(super) async fn wire_commands(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: Vec<(u64, u32, Vec<u8>)>,
) -> TestResult<Vec<Vec<u8>>> {
    wire_commands_observing(owner, admitted, commands, |_| {}, |_, _| {}).await
}

/// Keep the conversation on one transport while advancing the NPC limiter.
pub(super) async fn wire_npc_commands(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: Vec<(u64, u32, Vec<u8>)>,
) -> TestResult<Vec<Vec<u8>>> {
    use oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS;
    use oteryn_protocol_oteryn::npc_service::MAX_TALK_INTENTS_PER_SECOND;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    let capacity = MAX_TALK_INTENTS_PER_SECOND as usize;
    let windows = u64::try_from(commands.len().div_ceil(capacity))?;
    let elapsed = Duration::from_micros(RATE_WINDOW_MICROS * windows);
    let next_origin = owner.clock_origin.checked_sub(elapsed).ok_or("NPC fixture clock")?;
    let clock = owner.freeze_owner_clock_for_test();
    let time = owner.states.test_owner_time.clone();
    let result = wire_commands_observing(owner, admitted, commands, move |index| {
        if index.is_multiple_of(capacity) {
            time.fetch_add(RATE_WINDOW_MICROS, Relaxed);
        }
    }, |_, _| {})
    .await;
    owner.clock_origin = next_origin;
    drop(clock);
    result
}

pub(super) async fn wire_commands_observing(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: Vec<(u64, u32, Vec<u8>)>,
    mut before_send: impl FnMut(usize) + Send + 'static,
    mut observe: impl FnMut(usize, oteryn_protocol_oteryn::CommandStatus) + Send + 'static,
) -> TestResult<Vec<Vec<u8>>> {
    use crate::gameplay_transport::connection::ConnectionEnd;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let connection_generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let receiving = async move {
        let mut results = Vec::with_capacity(commands.len());
        for (index, (id, kind, payload)) in commands.into_iter().enumerate() {
            before_send(index);
            let frame = oteryn_protocol_oteryn::encode_client_command(
                connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            client
                .write_all(&u32::try_from(frame.len())?.to_be_bytes())
                .await?;
            client.write_all(&frame).await?;
            loop {
                let mut prefix = [0; 4];
                client
                    .read_exact(&mut prefix)
                    .await
                    .map_err(|error| format!("quest wire command {id} type {kind}: {error}"))?;
                let mut frame = vec![0; u32::from_be_bytes(prefix) as usize];
                client.read_exact(&mut frame).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        .map_err(debug)?;
                    assert_eq!(command.command_id, id);
                    observe(index, command.status);
                    results.push(command.payload.to_vec());
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok(results)
    };
    let reader = tokio::spawn(async move {
        let result: TestResult<_> = receiving.await;
        result.map_err(|error| error.to_string())
    });
    let end = boxed_quest_connection(&mut server, *admitted, owner).await;
    if let ConnectionEnd::AdmittedThenClosed(_, error) = &end {
        eprintln!("quest wire connection closed: {error:?}");
    }
    drop(server);
    let result = reader.await?.map_err(Into::into);
    if let ConnectionEnd::AdmittedThenDisconnected(a) | ConnectionEnd::AdmittedThenClosed(a, _) =
        end
    {
        *admitted = a;
    }
    result
}

pub(super) use scenario::{npc_scenario, pin_scenario_future, scenario};

#[allow(
    unused_imports,
    reason = "per-quest stateless PG cases are independently picked after the common harness"
)]
pub(super) use scenario::stateless_scenario;

#[path = "quest_world_callbacks/scenario.rs"]
pub(super) mod scenario;

#[path = "quest_world_callbacks/actions.rs"]
pub(super) mod actions;

#[path = "quest_world_callbacks/assertions.rs"]
pub(super) mod assertions;

#[path = "quest_world_callbacks/lions_rock.rs"]
pub(super) mod lions_rock;

#[path = "quest_world_callbacks/literal_uses.rs"]
pub(super) mod literal_uses;

#[path = "quest_world_callbacks/rotten_blood.rs"]
pub(super) mod rotten_blood;

#[path = "quest_world_callbacks/stateless.rs"]
pub(super) mod stateless;

#[path = "quest_world_callbacks/unnatural_selection.rs"]
pub(super) mod unnatural_selection;

#[path = "quest_world_callbacks/vortex.rs"]
mod vortex;

pub(super) fn world_with_objects(
    callback: &Callback,
    trigger: Position,
    objects: &[(Position, u16)],
    appearances: &[u16],
) -> TestResult<crate::map::boot::BundleWorld> {
    world_with_extra(
        callback,
        trigger,
        callback.selector.appearance.unwrap_or(100),
        1,
        objects,
        appearances,
        None,
    )
}

pub(super) fn world_with_native_items(
    callback: &Callback,
    trigger: Position,
    objects: &[(Position, u16)],
    native: &crate::content::native_gameplay::NativeGameplayState,
    items: &[(Position, u32)],
) -> TestResult<crate::map::boot::BundleWorld> {
    world_with_extra(
        callback,
        trigger,
        callback.selector.appearance.unwrap_or(100),
        1,
        objects,
        &[],
        Some((native, items)),
    )
}

pub(super) fn world_with_cells(
    callback: &Callback,
    trigger: Position,
    cells: &[Position],
) -> TestResult<crate::map::boot::BundleWorld> {
    world_cells(
        callback,
        trigger,
        callback.selector.appearance.unwrap_or(100),
        1,
        &[],
        &[],
        None,
        cells,
    )
}

pub(super) async fn native_journal_description(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: super::AdmittedSession,
    quest_title: &str,
    mission_name: &str,
    completed: bool,
) -> TestResult<String> {
    native_journal_description_and_resume(
        owner,
        &mut admitted,
        quest_title,
        mission_name,
        completed,
    )
    .await
}

pub(super) async fn native_journal_description_and_resume(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    quest_title: &str,
    mission_name: &str,
    completed: bool,
) -> TestResult<String> {
    use crate::gameplay_transport::connection::{ConnectionEnd, FreshAdmissionAuthority};
    use crate::gameplay_transport::quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogObservation};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_client_ui::quest_log::{
        CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestPanel,
        QuestState, STATE_DOMAIN_QUEST_LOG, decode_quest_log, panel_text, request,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_snapshot_chunk, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    let actor = admitted.runtime_actor.ok_or("native journal actor")?;
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(actor, admitted.game_session_id, None)
        .await
    else {
        return Err("native quest journal unavailable".into());
    };
    // The client title index is conveyed by Content. Quest visibility and the
    // mission line come from the connection's live Quest Log domain.
    let titles: std::collections::BTreeMap<_, _> = source.titles().into_iter().collect();
    let quest_index = titles
        .iter()
        .find(|(_, title)| title.as_str() == quest_title)
        .map(|(&index, _)| index)
        .ok_or_else(|| format!("{quest_title} title"))?;
    let queries = [QuestLogQuery::List, QuestLogQuery::Quest { quest_index }];
    let mut window = admitted.continuity.quest_log.queries;
    let now = tokio::time::Instant::now();
    if !queries.iter().all(|_| window.admit(now)) {
        tokio::time::sleep(QUEST_LOG_QUERY_WINDOW).await;
    }
    let current = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let play = async move {
        let mut panel = QuestPanel {
            titles,
            ..QuestPanel::default()
        };
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    if let Some(domain) = domains
                        .into_iter()
                        .find(|d| d.domain_id == STATE_DOMAIN_QUEST_LOG)
                    {
                        panel.state = QuestState::from_snapshot(
                            &[CAPABILITY_QUEST_LOG_V1],
                            Some(&oteryn_session::GatedSnapshot {
                                domain_id: domain.domain_id,
                                snapshot_type: domain.snapshot_type,
                                revision: domain.revision,
                                payload: domain.payload.to_vec(),
                            }),
                        )
                        .map_err(debug)?;
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        for (offset, query) in queries.into_iter().enumerate() {
            let payload = request(&mut panel, &query).map_err(debug)?;
            let command = encode_client_command(
                current.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: current
                        .continuity
                        .next_command_id
                        .checked_add(u64::try_from(offset)?)
                        .ok_or("Quest Log command overflow")?,
                    command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &command).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::StateDelta {
                    continue;
                }
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id != STATE_DOMAIN_QUEST_LOG {
                    continue;
                }
                panel
                    .state
                    .apply(&oteryn_session::AppliedDelta {
                        server_sequence: envelope.server_sequence(),
                        base_revision: delta.base_revision,
                        new_revision: delta.new_revision,
                        value: decode_quest_log(delta.payload).map_err(debug)?,
                    })
                    .map_err(debug)?;
                break;
            }
        }
        let mission = panel
            .journal_line()
            .filter(|line| line.quest_index == quest_index)
            .and_then(|line| {
                line.missions
                    .iter()
                    .find(|mission| mission.name == mission_name)
            })
            .ok_or_else(|| format!("{mission_name} native mission"))?;
        assert_eq!(mission.done, completed);
        let description = mission.text.clone();
        assert!(!description.is_empty());
        panel.mission = Some(mission.mission_index);
        let text = panel_text(&panel);
        assert!(text.contains(quest_title) && text.contains(mission_name));
        assert!(text.contains(&description));
        assert_eq!(
            text.contains(&format!("{mission_name} (completed)")),
            completed
        );
        Ok::<_, Box<dyn std::error::Error>>(description)
    };
    let (end, result) = tokio::join!(
        boxed_quest_connection(&mut server, current, owner),
        tokio::time::timeout(std::time::Duration::from_secs(30), play)
    );
    let description = result??;
    let ConnectionEnd::AdmittedThenDisconnected(continuation) = end else {
        return Err("native journal connection did not preserve command continuity".into());
    };
    *admitted = continuation;
    Ok(description)
}
