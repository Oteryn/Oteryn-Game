use crate::content::channel_content_pin::ChannelContentPin;
use super::fixture::{Harness, debug, id, run};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::foundation::{
    ChannelRuntimeV1, MessageType, MovementLocalPosition, decode_wire_envelope,
};

use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};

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
        runtime.initialize_pinned_test_position(actor, MovementLocalPosition {
            x: 300, y: 300, floor: 0,
        }).map_err(debug)?;
        actor
    };
    let result = observe_blocked(owner, h, lock, operation, Some((actor, hold_after_unlock))).await?;
    assert_eq!(owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position().x, 301);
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
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *blocker).await?;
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
        let available = owner.runtime.try_lock().is_ok() && owner.states.spell_states.try_lock().is_ok();
        waited??;
        if let Some((actor, hold)) = bystander {
            let mut runtime = owner.runtime.try_lock().map_err(|_| "runtime held during encounter write")?;
            let context = runtime.encounter_position_context();
            let (carrier, continuity) = runtime.encounter_parts_mut();
            let before = carrier.read_position(continuity, actor.0).map_err(debug)?;
            carrier.compare_commit_position(continuity, before, context, crate::domain::carrier_values::LocalPosition {
                x: 301, y: 300, floor: 0,
            }).map_err(debug)?;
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
        assert!(available, "channel owners unavailable while waiting on {lock}");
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
    if name == "m01b/asura-palace/s1/entry" || name == super::m01c_stampede_entry_fixtures::CALLBACK {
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
    if name == "engitem-native-seal-paint" || name == super::engitem_seal_paint_lost_ack_fixtures::NAME {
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

pub(super) async fn input_item(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    offering: &oteryn_gameplay_quests::quest::world_callbacks::Offering,
    n: u64,
    carried: bool,
) -> TestResult {
    use crate::durability::{
        DurabilityError,
        item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest},
        item_mint::{
            GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
        },
        item_transfer::{
            ItemTransferDestination, ItemTransferError, ItemTransferOutcome, ItemTransferRequest,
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
        revision_ref: "definition-r1".into(),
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
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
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
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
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
            },
        )
        .await
        .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    let permit = owner.spell_lane_permit().await.ok_or("lane")?;
    let ItemMintOutcome::Committed(item) = owner
        .root
        .commit_item_mint(&permit, owner.character, owner.holder, &mut candidate)
        .await
        .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?
    else {
        return Err("mint".into());
    };
    let command = |offset| -> TestResult<_> {
        Ok(crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(1000 + n * 10 + offset)
                .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?,
        ))
    };
    let mut transfer = owner
        .root
        .freeze_item_transfer(
            owner.character,
            owner.holder,
            fence,
            ItemTransferRequest {
                weight_generation_digest: native.source_digest(),
                command: command(0)?,
                source_item_instance_id: item.item_instance_id,
                destination: ItemTransferDestination::MainBackpack,
                item: facts,
                backpack: Some(
                    generation_item_facts(
                        native,
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2854".into(),
                            revision_ref: "definition-r1".into(),
                        },
                    )
                    .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?,
                ),
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
            &NativeItemWeights(native),
        )
        .await
        .map_err(|error| format!("input item n={n} at line {}: {error:?}", line!()))?;
    let weights = NativeItemWeights(native);
    let commit = async |transfer: &mut _| {
        owner.root.commit_item_transfer(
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
    if callback.key.ends_with(super::serpentine_tower_fixtures::NAME) {
        // Scene evacuation requires source-aware tile facts at its landings.
        data.manifest.palette[0].key = "oteryn:terrain.tibia.i423".into();
    } else if callback.key == oteryn_gameplay_quests::quest::targuna_ram::KEY {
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
        && let Some(recipe) = oteryn_gameplay_quests::quest::carried_step::RECIPES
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
        for (appearance, position) in super::l6_ancient_tombs_fixtures::INSTRUMENTS.into_iter().skip(1) {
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
                pickupable: !matches!(key, "oteryn:item.tibia.i2184" | "oteryn:item.tibia.i42075" | "oteryn:item.tibia.i39949"),
                door: false,
            })
        },
    )
    .map_err(debug)
}

pub(super) async fn wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    let (result, _) = wire_command(owner, admitted, id, kind, Some(payload), None).await?;
    Ok(result)
}

pub(super) async fn wire_corpse_use(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    corpse: [u8; 16],
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_protocol_oteryn::{
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        world_object::{CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT},
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    };

    let mut supported = admitted.continuity.selected_capabilities.as_slice().to_vec();
    supported.extend([
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_ITEM_USE_V1,
    ]);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
            .ok_or("corpse USE capability selection")?;
    wire_command(owner, admitted, id, COMMAND_TYPE_USE_INTENT, None, Some(corpse)).await
}

async fn wire_command(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    mut payload: Option<Vec<u8>>,
    corpse: Option<[u8; 16]>,
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let generation = admitted.continuity.connection_generation;
    let selected = admitted.continuity.selected_capabilities;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let command = move |payload: &[u8]| {
        oteryn_protocol_oteryn::encode_client_command(
            generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)
    };
    if let Some(payload) = &payload {
        let frame = command(payload)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
    }
    // Keep the transport alive while a paced command is buffered. Closing its write half
    // before the result correctly disconnects a real client before the queued step runs.
    let receiving = async move {
        let mut result = None;
        let mut corpse_handle = None;
        loop {
            let mut prefix = [0; 4];
            match client.read_exact(&mut prefix).await {
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
            let mut frame = vec![0; u32::from_be_bytes(prefix) as usize];
            client.read_exact(&mut frame).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if let Some(identity) = corpse {
                use oteryn_protocol_oteryn::{
                    world_object::{UseIntent, UseTarget, encode_item_use_intent},
                    world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    world_spatial_entities::{EntityDetail, EntityFields, decode_world_spatial_entities_snapshot_with_fields},
                };
                if envelope.message_type() == MessageType::SnapshotChunk {
                    let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    for domain in domains.into_iter().filter(|domain| domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY) {
                        let (spatial, _) = decode_world_spatial_entities_snapshot_with_fields(domain.payload, EntityFields::selected(selected.as_slice())).map_err(debug)?;
                        corpse_handle = spatial.entities.iter().find_map(|entity| {
                            (entity.entity.identity == identity).then_some(entity.detail).and_then(|detail| match detail {
                                EntityDetail::Object { item_handle, .. } | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
                                _ => None,
                            })
                        });
                    }
                }
                if envelope.message_type() == MessageType::SnapshotCommit {
                    let intent = UseIntent {
                        target: UseTarget::Item(corpse_handle.ok_or("corpse handle in spatial snapshot")?),
                        use_with: None,
                        use_with_map_item: None,
                        use_with_position: None,
                    };
                    let encoded = encode_item_use_intent(&intent).map_err(debug)?;
                    let frame = command(&encoded)?;
                    client.write_u32(u32::try_from(frame.len())?).await?;
                    client.write_all(&frame).await?;
                    payload = Some(encoded);
                }
            }
            if envelope.message_type() == MessageType::CommandResult {
                let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(command.command_id, id);
                result = Some(command.payload.to_vec());
                client.shutdown().await?;
            }
        }
        Ok((result.ok_or("no command result")?, payload.ok_or("no command payload")?))
    };
    let reader = tokio::spawn(async move {
        let result: TestResult<_> = receiving.await;
        result.map_err(|error| error.to_string())
    });
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    if let ConnectionEnd::AdmittedThenClosed(_, error) = &end {
        eprintln!("quest wire command={id} type={kind} closed={error:?}");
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

pub(super) async fn wire_item_use(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    items: &mut Option<crate::gameplay_transport::item_view::SessionItemView>,
    intent: &oteryn_protocol_oteryn::world_object::UseIntent,
    attempts: usize,
) -> TestResult<UseDisposition> {
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, test_use_frame},
        session_ingress::{CommandAction, SessionCommandStream},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, encode_client_command, encode_command_result,
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        world_object::{
            CAPABILITY_ITEM_USE_V1, CAPABILITY_WORLD_INTERACTION_V1, COMMAND_TYPE_USE_INTENT,
            encode_item_use_intent, encode_use_result,
        },
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    };

    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_WORLD_INTERACTION_V1,
        ],
    )?;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("item USE fence")?
            .item_fence(),
    );
    let mut stream =
        SessionCommandStream::open(owner.session_commands(), admitted).ok_or("item USE stream")?;
    let command_id = stream.next_command_id();
    let generation = admitted.continuity.connection_generation;
    let sequence = admitted.continuity.server_sequence;
    assert!(matches!(
        stream
            .begin(command_id, generation, sequence, false)
            .map_err(debug)?,
        CommandAction::Execute
    ));
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let result = test_use_frame(owner, admitted, &frame, items)
        .await
        .ok_or("item USE dispatch")?
        .disposition;
    for _ in 1..attempts {
        let replay = test_use_frame(owner, admitted, &frame, items)
            .await
            .ok_or("item USE replay")?;
        assert_eq!(replay.disposition, result);
    }
    let status = if result == UseDisposition::Committed {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    let reply = encode_command_result(
        generation,
        sequence + 1,
        command_id,
        status,
        &encode_use_result(result).map_err(debug)?,
    )
    .map_err(debug)?;
    stream
        .terminalize(command_id, &reply)
        .ok_or("terminalize item USE")?;
    admitted.continuity.next_command_id = stream.next_command_id();
    admitted.continuity.server_sequence = sequence + 1;
    Ok(result)
}

pub(super) use scenario::scenario;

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
