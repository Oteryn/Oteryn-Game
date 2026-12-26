use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
#[path = "m49_elemental_arrival/historical.rs"]
mod historical;

use super::fixture::{Harness, debug, id};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::content::native_gameplay::NativeGameplayState;

use crate::gameplay_transport::connection::UseCommand;

use crate::gameplay_transport::item_move::{ItemMoveStep, LoopMove, LoopTarget, item_move};

use crate::gameplay_transport::item_view::ItemKey;

use crate::map::{overlay::TilePos, view::MapFacts};

use oteryn_gameplay_quests::quest::{
    elemental_spheres::{self, SummonRule},
    world_callbacks::Position,
};

use sha2::{Digest, Sha256};

fn revision(hash: [u8; 32]) -> String {
    format!(
        "sha256:{}",
        hash.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

pub(super) fn rule(name: &str) -> TestResult<&'static SummonRule> {
    elemental_spheres::rules()
        .iter()
        .find(|r| {
            name.contains(
                r.key
                    .rsplit('/')
                    .next()
                    .unwrap_or("unbound")
                    .trim_end_matches("_overlord"),
            )
        })
        .ok_or_else(|| "Elemental rule".into())
}

pub(super) fn start(name: &str) -> TestResult<Position> {
    let r = rule(name)?;
    Ok(Position {
        x: r.spawn.x + 1,
        ..r.spawn
    })
}

pub(super) fn world(
    native: &NativeGameplayState,
    name: &str,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    let r = rule(name)?;
    let rx = r.spawn.x / 256;
    let bytes: &[u8] = if rx == 129 {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z13-x129-y125.b3"
        ))
    } else {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z13-x130-y125.b3"
        ))
    };
    let minx = r.positions.iter().map(|p| p.x).min().ok_or("minimumx")? - 1;
    let miny = r.positions.iter().map(|p| p.y).min().ok_or("minimumy")? - 1;
    let maxx = r.positions.iter().map(|p| p.x).max().ok_or("maximumx")? + 2;
    let maxy = r.positions.iter().map(|p| p.y).max().ok_or("maximumy")? + 2;
    let appearance = r
        .charged
        .rsplit('i')
        .next()
        .ok_or("charge appearance")?
        .parse()?;
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes,
            region: (13, rx, 125),
            bounds: (minx, miny, maxx, maxy),
            start: (r.spawn.x + 1, r.spawn.y),
            expected: vec![],
        }],
        &[],
        &[appearance],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::durability::item_mint::{
        CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
        ItemMintRequest, TypedDefinitionRef,
    };
    use crate::foundation::ScopeOwnershipGeneration;
    let r = rule(name)?;
    if name.contains("-fields") {
        // This fixture creates actual player fields, so declare their real boot
        // capability closure; the writer still checks the current persisted guard.
        owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[11,30], actor.runtime_scope(), actor.scope_generation().get(), "policy-1",
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        ).map_err(debug)?;
    }
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native policies")?;
    let index = native.item_index().ok_or("Item index")?;
    let map = owner.bundle_map().ok_or("native map")?;
    let appearance: u16 = r
        .charged
        .rsplit('i')
        .next()
        .ok_or("charge appearance")?
        .parse()?;
    let after = map
        .facts
        .movement_item_facts(appearance)
        .ok_or("charge projection facts")?;
    let mut charged = Vec::new();
    // Seed the source charging operation's exact map projection. Arrivals still
    // read/fence these real native placements through the production owner.
    for (n, p) in r.positions.iter().enumerate() {
        if name.contains("-fields") {
            break;
        }
        let pos = TilePos {
            x: p.x,
            y: p.y,
            floor: p.floor,
        };
        let facts = map.facts.pinned();
        let tile = crate::map::view::compose_tile(&map.overlay, &facts, pos)
            .map_err(debug)?
            .ok_or("charge tile")?;
        let entry = tile.entries.last().ok_or("charge root")?;
        let crate::map::view::MapEntryKey::Base(key) = entry.source.key() else {
            return Err("native charge root".into());
        };
        let rev = map.facts.object_revision(key);
        if !(name.ends_with("missing") && n == 7) {
            let projection = (r.charged == "oteryn:item.tibia.i2126").then_some(
                crate::map::facts::QuestCallbackProjection::ItemPresence {
                    position: pos,
                    entry: after,
                },
            );
            let root_after = if projection.is_some() {
                entry.facts
            } else {
                after
            };
            assert!(map.facts.apply_quest_callback(
                key,
                rev,
                root_after,
                &[],
                &[],
                false,
                projection.as_ref()
            ));
            charged.push((key, rev + 1));
        }
    }
    let (frame, content) = {
        let mut runtime = owner.runtime.lock().await;
        // Match channel boot: both current and historical projectors require
        // the actual native companion policy for the committed creature.
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        (
            runtime.content_pin().frame_binding_digest().to_vec(),
            runtime.content_pin().server_artifact_digest(),
        )
    };
    let physical_map = revision(
        Sha256::digest(crate::map::overlay::map_revision(map.overlay.base()).as_bytes()).into(),
    );
    let physical_content = revision(content);
    let from = start(name)?;
    let source = GroundPlacement {
        spatial_position: [
            i32::from(from.x).to_be_bytes().as_slice(),
            i32::from(from.y).to_be_bytes().as_slice(),
            (-i16::from(from.floor)).to_be_bytes().as_slice(),
        ]
        .concat(),
        corpse_ref: id(77).to_vec(),
        map_revision: physical_map,
        content_revision: physical_content,
        native_room_placement_context: frame,
    };
    let field_race = name.ends_with("-fields-race");
    if name.contains("-fields") {
        let initial = if field_race || name.ends_with("missing") { 7 } else { 8 };
        seed_fields(owner, h, admitted, actor, r, &source, 0..initial).await?;
    }
    if name.contains("-fields") {
        let p = r.positions[0];
        let mut placement = source.clone();
        placement.spatial_position = [
            i32::from(p.x).to_be_bytes().as_slice(),
            i32::from(p.y).to_be_bytes().as_slice(),
            (-i16::from(p.floor)).to_be_bytes().as_slice(),
        ]
        .concat();
        // Ordinary loot has no spell collision row. Its presence beside the
        // charge must neither hide the field nor qualify the coin as a charge.
        let mut coin = h
            .root
            .freeze_item_mint(
                owner.character,
                owner.holder,
                ItemMintRequest {
                    cause: ItemMintCause::for_test(
                        owner.world_id,
                        owner.channel_id,
                        ScopeOwnershipGeneration::new(1).map_err(debug)?,
                        101,
                        1,
                        TypedDefinitionRef {
                            family: "LootTable".into(),
                            production_key: "fixture:m49.loot".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        "fixture:m49.field-neighbor".into(),
                        1,
                    ),
                    item: TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i3031".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    quantity: 1,
                    ground: placement,
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(debug)?;
        let permit = coin.fresh_death_lane_permit().await;
        assert!(matches!(
            h.root
                .commit_item_mint(&permit, owner.character, owner.holder, &mut coin)
                .await
                .map_err(debug)?,
            ItemMintOutcome::Committed(_)
        ));
        drop(permit);
    }
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: r.corpse.into(),
        revision_ref: index.revision(r.corpse).ok_or("corpse revision")?.into(),
    };
    let mut candidate = h
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause: ItemMintCause::for_test(
                    owner.world_id,
                    owner.channel_id,
                    ScopeOwnershipGeneration::new(1).map_err(debug)?,
                    100,
                    1,
                    TypedDefinitionRef {
                        family: "LootTable".into(),
                        production_key: "fixture:m49.loot".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
                    0,
                ),
                item: definition,
                quantity: 1,
                ground: source.clone(),
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    let ItemMintOutcome::Committed(corpse) = h
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            owner.holder,
            &mut candidate,
            id(41),
        )
        .await
        .map_err(debug)?
    else {
        return Err("native corpse MINT".into());
    };
    drop(permit);
    if name.ends_with("loot") {
        use crate::durability::item_mint::{CorpseContainerPlacement, CorpseLootMintRequest};
        let mut loot = h
            .root
            .freeze_corpse_loot_mint(
                owner.character,
                owner.holder,
                CorpseLootMintRequest {
                    cause: ItemMintCause::for_test(
                        owner.world_id,
                        owner.channel_id,
                        ScopeOwnershipGeneration::new(1).map_err(debug)?,
                        100,
                        1,
                        TypedDefinitionRef {
                            family: "LootTable".into(),
                            production_key: "fixture:m49.loot".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        "fixture:m49.loot-output".into(),
                        1,
                    ),
                    item: TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i3031".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    quantity: 7,
                    placement: CorpseContainerPlacement {
                        corpse_item_instance_id: corpse.item_instance_id,
                        placement_ordinal: 1,
                        fluid_subtype: None,
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(debug)?;
        let permit = loot.fresh_death_lane_permit().await;
        assert!(matches!(
            h.root
                .commit_corpse_loot_mint(&permit, owner.character, owner.holder, &mut loot)
                .await
                .map_err(debug)?,
            ItemMintOutcome::Committed(_)
        ));
        drop(permit);
    }
    let blocker = if name.ends_with("recover") {
        Some(
            owner
                .runtime
                .lock()
                .await
                .admit_encounter_actor(
                    "fixture:m49.blocker",
                    1,
                    crate::foundation::MovementLocalPosition {
                        x: i32::from(r.spawn.x),
                        y: i32::from(r.spawn.y),
                        floor: -i16::from(r.spawn.floor),
                    },
                )
                .map_err(debug)?,
        )
    } else {
        None
    };
    if name.ends_with("ack") {
        sqlx::query("CREATE FUNCTION m49_ack_fail() RETURNS trigger LANGUAGE plpgsql AS $$BEGIN RAISE EXCEPTION 'M49 injected unknown ACK'; END$$").execute(&h.pool).await?;
        sqlx::query("CREATE TRIGGER m49_ack_fail BEFORE INSERT ON game_elemental_boss_realizations FOR EACH ROW EXECUTE FUNCTION m49_ack_fail()").execute(&h.pool).await?;
    }
    let request = LoopMove {
        slot: None,
        item: ItemKey::Instance(corpse.item_instance_id),
        count: None,
        target: LoopTarget::Ground(oteryn_protocol_oteryn::item_view::WorldTilePosition {
            x: i32::from(r.spawn.x),
            y: i32::from(r.spawn.y),
            floor: i16::from(r.spawn.floor),
        }),
    };
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 4901,
        item_fence: admitted.item_fence,
    };
    use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
        encode_item_move_intent_for,
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default())
        .with_map_view()
        .with_equip_drop();
    let handle = view
        .map_view(&[request.item], |table| {
            table
                .handle(&request.item)
                .ok_or(crate::gameplay_transport::item_view::ItemViewError::Exhausted)
        })
        .map_err(debug)?;
    let selection = ItemMoveSelection {
        manual_sort: false,
        equip_drop: true,
        container_tree: false,
        world_interaction: true,
    };
    let LoopTarget::Ground(to) = request.target else {
        return Err("native destination".into());
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: handle,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                floor: -to.floor,
                ..to
            }),
        },
        selection,
    )
    .map_err(debug)?;
    // Historical receipts remain replayable through the real dispatcher before
    // it resolves the now-retired corpse handle. New arrivals never use this ABI.
    let historical = if name.ends_with("recover") || name.ends_with("ack") {
        Some(historical::seed(owner, h, command, r, corpse.item_instance_id, &charged).await?)
    } else {
        None
    };
    let moving = item_move(owner, actor, command, &payload, selection, false, &mut view);
    let result = if field_race {
        use crate::gameplay_transport::loop_move::GROUND_MOVE_READ;
        let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let moving = GROUND_MOVE_READ.scope((barrier.clone(), Default::default()), moving);
        tokio::pin!(moving);
        tokio::select! {
            result = &mut moving => return Err(format!("move ended before revalidation: {result:?}").into()),
            () = barrier.0.notified() => {}
        }
        seed_fields(owner, h, admitted, actor, r, &source, 7..8).await?;
        barrier.1.notify_one();
        moving.await
    } else {
        moving.await
    };
    let result = if name == "m49-energy" && matches!(result, ItemMoveStep::RetryPrecommitSql) {
        // A timed-out pass can retire the holder. Wait for the root to recover and
        // retry the same command once through the receipt-first dispatcher.
        owner.root.await_ready().await?;
        item_move(owner, actor, command, &payload, selection, false, &mut view).await
    } else {
        result
    };
    assert!(
        matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "native arrival {name}: {result:?}"
    );
    // The real command dispatcher classifies a committed occurrence before
    // resolving the now-retired corpse's old map handle.
    let replay = item_move(owner, actor, command, &payload, selection, false, &mut view).await;
    assert!(matches!(
        replay,
        ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
    ));
    let historical_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_elemental_altar_receipts")
            .fetch_one(&h.pool)
            .await?;
    let current_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_elemental_arrival_receipts")
            .fetch_one(&h.pool)
            .await?;
    let count = if let Some(receipt) = &historical {
        let persisted: (Vec<u8>, Vec<u8>, i64) = sqlx::query_as(
            "SELECT uuid_send(transaction_id),uuid_send(event_id), \
             (SELECT count(*) FROM game_item_loop_move_receipts) \
             FROM game_item_loop_move_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        )
        .bind(command.game_session_id.as_bytes().as_slice())
        .bind(command.command_id.to_string())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            persisted,
            (
                receipt.transaction_id.to_vec(),
                receipt.event_id.to_vec(),
                1
            )
        );
        assert_eq!(
            current_count, 0,
            "historical wire replay must not consume or summon again"
        );
        if name.ends_with("recover") {
            historical::preserve_pending(owner, h, actor, command, r, &source).await?;
        }
        owner.drain_elemental_altar_bosses().await;
        historical_count
    } else {
        assert_eq!(
            historical_count, 0,
            "new arrivals have exactly one current writer"
        );
        current_count
    };
    if name.ends_with("missing") {
        assert_eq!(count, 0);
        let state:(i16,i64,i64)=sqlx::query_as("SELECT lifecycle,quantity,(SELECT count(*) FROM game_item_ground_locations g WHERE g.item_instance_id=i.item_instance_id) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(corpse.item_instance_id.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(state, (1, 1, 1));
        let runtime = owner.runtime.lock().await;
        assert!(
            !runtime
                .current_live_creature_candidates(4096)
                .map_err(debug)?
                .iter()
                .any(|actor| runtime.companion_snapshot(*actor).is_ok_and(|s| s
                    .state
                    .policy
                    .definition_key
                    == r.creature))
        );
    } else {
        assert_eq!(count, 1);
        if historical.is_none() {
            let atomic: (i16, i64, bool, bool, i64) = sqlx::query_as(
                "SELECT i.lifecycle,i.quantity,r.created_xact_id=m.created_xact_id, \
                 b.created_xact_id=r.created_xact_id, \
                 (SELECT count(*) FROM game_elemental_boss_leases l WHERE l.transaction_id=r.transaction_id) \
                 FROM game_elemental_arrival_receipts r \
                 JOIN game_item_loop_move_receipts m ON m.transaction_id=r.move_transaction_id \
                 JOIN game_elemental_summon_intents b ON b.transaction_id=r.transaction_id \
                 JOIN game_item_instances i ON i.item_instance_id=r.corpse_item_instance_id",
            ).fetch_one(&h.pool).await?;
            assert_eq!(atomic, (2, 0, true, true, 1));
            if name.ends_with("response") {
                recover_without_projection(owner).await?;
            }
            assert!(
                owner
                    .boss_spawn_pass(&mut Default::default())
                    .await
                    .map_err(|_| "current elemental owner pass")?
            );
        }
        if let Some(blocker) = blocker {
            let realizations: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_elemental_boss_realizations")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(realizations, 0);
            let arrival: Vec<u8> = sqlx::query_scalar(
                "SELECT uuid_send(transaction_id) FROM game_elemental_altar_receipts LIMIT 1",
            )
            .fetch_one(&h.pool)
            .await?;
            let mut stale = blocker;
            stale.0.set_scope_generation(
                crate::foundation::ScopeOwnershipGeneration::new(2).map_err(debug)?,
            );
            owner
                .states
                .quest_callbacks
                .elemental
                .lock()
                .map_err(|_| "actor cache")?
                .insert(arrival.try_into().map_err(|_| "arrival UUID")?, stale);
            owner
                .runtime
                .lock()
                .await
                .remove_encounter_actor(blocker)
                .map_err(debug)?;
            let (key, rev) = charged.first_mut().ok_or("charged readset")?;
            assert!(
                map.facts
                    .apply_quest_callback(*key, *rev, after, &[], &[], false, None)
            );
            *rev += 1;
            owner.drain_elemental_altar_bosses().await;
        }
        if name.ends_with("ack") {
            let realizations: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_elemental_boss_realizations")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(realizations, 0);
            let boss = {
                let mut runtime = owner.runtime.lock().await;
                let boss = runtime
                    .current_live_creature_candidates(4096)
                    .map_err(debug)?
                    .into_iter()
                    .find(|actor| {
                        runtime.matches_live_creature_identity(*actor, r.creature.as_bytes())
                    })
                    .ok_or("unacknowledged boss")?;
                assert!(runtime.actor_spell_reserved(boss));
                assert!(
                    runtime.remove_encounter_actor(boss).is_err(),
                    "unknown ACK must prevent death/removal before the latch records its exact actor"
                );
                boss
            };
            // Lose the volatile memo while the ACK is still failing. The real
            // owner reconstructs only the matching installed source reservation.
            owner
                .states
                .quest_callbacks
                .elemental
                .lock()
                .map_err(|_| "actor cache")?
                .clear();
            owner.drain_elemental_altar_bosses().await;
            sqlx::query("DROP TRIGGER m49_ack_fail ON game_elemental_boss_realizations")
                .execute(&h.pool)
                .await?;
            // Persist ACK but omit its physical projection, simulating a lost
            // successful response. The next owner pass must read it afresh.
            let arrival: Vec<u8> = sqlx::query_scalar(
                "SELECT uuid_send(transaction_id) FROM game_elemental_altar_receipts LIMIT 1",
            )
            .fetch_one(&h.pool)
            .await?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("realization lane")?;
            assert!(
                owner
                    .root
                    .record_altar_boss_realization(
                        &permit,
                        owner.character,
                        owner.holder,
                        arrival.try_into().map_err(|_| "arrival UUID")?,
                        boss
                    )
                    .await
                    .map_err(debug)?
            );
            drop(permit);
            assert!(owner.runtime.lock().await.actor_spell_reserved(boss));
        }
        if name.ends_with("loot") {
            let retired: (i64, bool) = sqlx::query_as(
                "SELECT count(*),bool_and(i.lifecycle=2 AND i.quantity=0 AND proof.created_xact_id=r.created_xact_id) \
                 FROM game_elemental_arrival_receipts r \
                 JOIN LATERAL (SELECT r.corpse_item_instance_id AS item_instance_id,r.transaction_id,r.created_xact_id \
                   UNION ALL SELECT l.item_instance_id,l.transaction_id,l.created_xact_id \
                   FROM game_elemental_loot_retire_receipts l WHERE l.arrival_transaction_id=r.transaction_id) proof ON true \
                 JOIN game_item_instances i ON i.item_instance_id=proof.item_instance_id AND i.last_transaction_id=proof.transaction_id",
            ).fetch_one(&h.pool).await?;
            assert_eq!(retired, (2, true));
        }
        let runtime = owner.runtime.lock().await;
        let census = runtime
            .current_live_creature_candidates(4096)
            .map_err(debug)?;
        let bosses = census
            .into_iter()
            .filter(|a| {
                runtime
                    .companion_snapshot(*a)
                    .is_ok_and(|s| s.state.policy.definition_key == r.creature)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            bosses.len(),
            1,
            "boss must be physically realized by native ingress"
        );
        assert_eq!(
            runtime
                .read_actor_position(bosses[0])
                .map_err(debug)?
                .position(),
            crate::foundation::MovementLocalPosition {
                x: i32::from(r.spawn.x),
                y: i32::from(r.spawn.y),
                floor: -i16::from(r.spawn.floor)
            }
        );
        drop(runtime);
        if historical.is_some() {
            owner.drain_elemental_altar_bosses().await;
            assert!(!owner.runtime.lock().await.actor_spell_reserved(bosses[0]));
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_elemental_boss_realizations")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(count, 1);
        } else {
            assert!(
                owner
                    .boss_spawn_pass(&mut Default::default())
                    .await
                    .map_err(|_| "replayed current elemental owner pass")?
            );
            let runtime = owner.runtime.lock().await;
            let spawns = runtime.boss_spawns();
            assert_eq!(spawns.len(), 1);
            assert_eq!(spawns[0].actor, Some(bosses[0]));
            drop(runtime);
            let clocks: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_elemental_summon_intents), \
                 (SELECT count(*) FROM game_boss_spawn_clocks WHERE spawn_key LIKE 'qn1.elemental:%')",
            ).fetch_one(&h.pool).await?;
            assert_eq!(clocks, (1, 1));
            if name.ends_with("-kill") {
                let full_scope = if name.contains("-released-exhaustion-") {
                    Some(Box::pin(fill_corpse_capacity(owner, h, &source)).await?)
                } else {
                    None
                };
                Box::pin(settle_altar_boss_death(owner, admitted, h, actor, bosses[0], full_scope))
                    .await?;
            }

        }
    }
    if name.contains("-fields") {
        let fields:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i2126' AND lifecycle=1 AND quantity=1").fetch_one(&h.pool).await?;
        assert_eq!(fields, if name.ends_with("missing") { 7 } else { 8 });
    }
    for (key, rev) in charged {
        assert_eq!(map.facts.object_revision(key), rev);
    }
    Ok(())
}

async fn fill_corpse_capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    ground: &crate::durability::item_mint::GroundPlacement,
) -> TestResult<[u8; 16]> {
    use crate::durability::item_mint::{
        CORPSE_MATERIALIZATION_PURPOSE_KEY, ItemMintCause, ItemMintOutcome, ItemMintRequest,
        TypedDefinitionRef,
    };
    use crate::foundation::ScopeOwnershipGeneration;

    // The limit of the store, made small enough to fill.
    let cap = 64_u32;
    crate::durability::item_mint::limit_ground_corpses_for_test(&h.pool, cap).await?;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "fixture:m49.capacity_corpse".into(),
        revision_ref: "definition-r1".into(),
    };
    let permit = owner.spell_lane_permit().await.map_err(debug)?;
    let mut oldest = None;
    for actor in 10_000..10_000 + cap {
        let mut corpse = owner
            .root
            .freeze_item_mint(
                owner.character,
                owner.holder,
                ItemMintRequest {
                    cause: ItemMintCause::for_test(
                        owner.world_id,
                        owner.channel_id,
                        ScopeOwnershipGeneration::new(1).map_err(debug)?,
                        actor,
                        1,
                        definition.clone(),
                        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
                        0,
                    ),
                    item: definition.clone(),
                    quantity: 1,
                    ground: ground.clone(),
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(debug)?;
        let ItemMintOutcome::Committed(corpse) = owner
            .root
            .commit_corpse_mint(&permit, owner.character, owner.holder, &mut corpse, id(41))
            .await
            .map_err(debug)?
        else {
            return Err("fresh capacity fixture corpse".into());
        };
        oldest.get_or_insert(corpse.item_instance_id);
    }
    oldest.ok_or_else(|| "first capacity fixture corpse".into())
}

async fn settle_altar_boss_death(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    player: crate::foundation::ExactActorRef,
    boss: crate::foundation::ExactActorRef,
    full_scope: Option<[u8; 16]>,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
    use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
    let session = admitted.game_session_id;
    {
        let mut runtime = owner.runtime.lock().await;
        let lease = runtime.bound_attacker_lease(player, session).map_err(debug)?;
        let target = runtime.companion_snapshot(boss).map_err(debug)?;
        let now = owner.owner_now().get();
        runtime
            .borrow_exact_actor_commit_at(now / 1_000)
            .commit_damage_for_bound_attacker(
                boss,
                player,
                CommandRef::new(session, CommandId::new(900).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: target.state.policy.definition_key.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"m49-live-boss-death",
                    damage: target.health,
                },
            )
            .map_err(debug)?;
        let attack = owner.states.attack.lock().await;
        attack.kills().boss_damage_dealt(&runtime, boss, player, session);
        record_creature_kill(
            &mut runtime,
            KillSink {
                queue: attack.kills(),
                rewards: owner.reward_table(),
                prey: None,
                activity: &[],
                charms: None,
            },
            boss,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor: player,
            },
            now / 1_000,
            Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now)),
        );
        assert!(attack.kills().has_session(session));
    }
    if let Some(oldest) = full_scope {
        use crate::durability::item_decay_retire::{CORPSE_DECAY_AFTER_MS, CorpseDecayFence};

        for _ in 0..3 {
            owner.root.maintain_ready_once().await.map_err(debug)?;
            assert_eq!(owner.drain_kill_rewards(session).await, DrainOutcome::Deferred);
        }
        let work: i16 = sqlx::query_scalar(
            "SELECT work_units_used FROM game_item_mint_reservations
             WHERE loot_purpose_key='CORPSE_MATERIALIZATION' AND death_actor_local_id=$1",
        )
        .bind(i64::from(boss.actor_local_id()))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(work, 3);
        let queue = owner.states.attack.lock().await.kills().clone();
        assert!(queue.discard_gone(session, None));
        for _ in 0..4 {
            owner.root.maintain_ready_once().await.map_err(debug)?;
            owner.drain_released_boss_clocks().await;
            assert!(queue.has_session(session));
        }

        // Age one filler as in the corpse decay harness, then retire it through
        // the real Channel writer while the other 63 corpses remain on Ground.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_item_mint_receipts SET materialized_at =
                floor(extract(epoch FROM clock_timestamp())*1000)::bigint - $2
             WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(oldest.as_slice())
        .bind(CORPSE_DECAY_AFTER_MS + 1_000)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let permit = owner.spell_lane_permit().await.map_err(debug)?;
        owner
            .root
            .retire_decayed_corpse(
                &permit,
                owner.character,
                owner.holder,
                CorpseDecayFence {
                    runtime_scope: boss.runtime_scope(),
                    scope_ownership_generation: boss.scope_generation(),
                },
                oldest,
            )
            .await
            .map_err(debug)?;
        drop(permit);
        owner.root.maintain_ready_once().await.map_err(debug)?;
        owner.drain_released_boss_clocks().await;
        eprintln!("RELEASED_ELEMENTAL_LOOT_EXHAUSTION_PG_EXECUTED");
    } else {
        assert_eq!(owner.drain_kill_rewards(session).await, DrainOutcome::Drained);
    }
    let settled: (String, i16, i64, i64) = sqlx::query_as(
        "SELECT cycle::text,state,(SELECT count(*) FROM game_elemental_boss_leases),
           (SELECT count(*) FROM game_item_mint_receipts WHERE loot_purpose_key='CORPSE_MATERIALIZATION' AND death_actor_local_id=$1)
         FROM game_boss_spawn_clocks WHERE spawn_key LIKE 'qn1.elemental:%'",
    )
    .bind(i64::from(boss.actor_local_id()))
    .fetch_one(&h.pool)
    .await?;
    eprintln!("ELEMENTAL_ALTAR_BOSS_KILL_PG_EXECUTED");
    assert_eq!(settled, ("1".into(), 3, 0, 1));
    assert_eq!(owner.drain_kill_rewards(session).await, DrainOutcome::Drained);
    if full_scope.is_some() {
        let work: Vec<(String, i16, bool)> = sqlx::query_as(
            "SELECT r.loot_purpose_key,r.work_units_used,EXISTS (
                 SELECT 1 FROM game_item_mint_receipts m WHERE m.transaction_id=r.transaction_id)
             FROM game_item_mint_reservations r
             WHERE r.death_actor_local_id=$1
               AND r.loot_purpose_key IN ('CORPSE_MATERIALIZATION','ELEMENTAL_BOSS_CLOCK_RECOVERY')
             ORDER BY r.loot_purpose_key",
        )
        .bind(i64::from(boss.actor_local_id()))
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            work,
            [
                ("CORPSE_MATERIALIZATION".into(), 3, true),
                ("ELEMENTAL_BOSS_CLOCK_RECOVERY".into(), 1, false),
            ]
        );
    }
    Ok(())
}

async fn recover_without_projection(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    use crate::durability::item_decay_retire::CorpseDecayFence;
    use crate::durability::item_loop_move::{ElementalSummonProjection, ElementalSummonScope};
    let (binding, pin) = {
        let runtime = owner.runtime.lock().await;
        assert!(runtime.boss_spawns().is_empty());
        (runtime.binding(), runtime.content_pin().clone())
    };
    let map = owner.bundle_map().ok_or("current recovery map")?;
    let projection = ElementalSummonProjection {
        scope: ElementalSummonScope {
            map: map.overlay.base().digest(),
            reset_epoch: owner.reset_epoch,
        },
        content: pin.server_artifact_digest(),
        frame: pin.frame_binding_digest(),
    };
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("current recovery lane")?;
    let fence = CorpseDecayFence {
        runtime_scope: binding.runtime_scope(),
        scope_ownership_generation: binding.scope_generation(),
    };
    let clocks = owner
        .root
        .recover_elemental_summons(&permit, owner.character, owner.holder, fence, projection)
        .await
        .map_err(debug)?;
    assert_eq!(clocks.len(), 1);
    assert_eq!(clocks[0].owner_generation, binding.scope_generation());
    // The database committed its claim, but no actor receives this response.
    // Retrying the current owner read must recover that exact committed clock.
    assert!(owner.runtime.lock().await.boss_spawns().is_empty());
    let recovered = owner
        .root
        .recover_elemental_summons(&permit, owner.character, owner.holder, fence, projection)
        .await
        .map_err(debug)?;
    assert_eq!(recovered, clocks);
    let stale = CorpseDecayFence {
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(
            binding.scope_generation().get() + 1,
        )
        .map_err(debug)?,
        ..fence
    };
    assert!(
        owner
            .root
            .recover_elemental_summons(&permit, owner.character, owner.holder, stale, projection)
            .await
            .is_err()
    );
    assert!(owner.runtime.lock().await.boss_spawns().is_empty());
    Ok(())
}

/// Fixture cast/cost, but real native qualification, current guard and Item writer.
async fn seed_fields(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: &AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    rule: &SummonRule,
    at: &crate::durability::item_mint::GroundPlacement,
    ordinals: std::ops::Range<usize>,
) -> TestResult {
    use crate::durability::spell_item_transaction::{
        apply_spell_items_in_transaction, assert_spell_item_authority_in_transaction,
    };
    use crate::durability::spell_items_abi::*;
    use crate::foundation::{CommandId, CommandRef};
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native fields")?;
    let policy = native
        .item_policy_for_source_id(2126)
        .ok_or("native energy field")?;
    let definition = crate::durability::native_world_items::qualify_source_field_chain(
        native,
        QualifiedItemDefinition::from_native_policy(policy).map_err(debug)?,
    )
    .map_err(debug)?;
    assert_eq!(definition.field_class, SpellFieldClass::Field);
    let blocks_movement = policy
        .record()
        .attributes
        .blocks_movement
        .ok_or("field movement")?;
    let blocks_projectile = policy
        .record()
        .attributes
        .blocks_projectile
        .ok_or("field projectile")?;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("field fence")?;
    let part = u8::try_from(ordinals.start)?;
    let command = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(4900 - u64::from(part)).map_err(debug)?,
    );
    let mut operations = Vec::new();
    for ordinal in ordinals {
        let p = rule.positions.get(ordinal).ok_or("energy field position")?;
        let mut placement = at.clone();
        placement.spatial_position = [
            i32::from(p.x).to_be_bytes().as_slice(),
            i32::from(p.y).to_be_bytes().as_slice(),
            (-i16::from(p.floor)).to_be_bytes().as_slice(),
        ]
        .concat();
        operations.push(SpellItemOperation::MintGround {
            item_instance_id: id(180 + u8::try_from(ordinal)?),
            definition: definition.clone(),
            quantity: 1,
            placement,
            lifetime_millis: None,
            blocks_movement,
            blocks_projectile,
            description: None,
        });
    }
    let request = SpellItemTransactionRequest {
        swing_ordinal: None,
        command,
        spell: crate::durability::item_mint::TypedDefinitionRef {
            family: "Spell".into(),
            production_key: "fixture:m49.energy-charge".into(),
            revision_ref: "definition-r1".into(),
        },
        catalog_digest: native.source_digest(),
        transaction_id: id(188 - part),
        event_id: id(189 + part),
        cost: CastCostBinding {
            vitals_revision_before: 1,
            vitals_revision_after: 2,
            mana_before: 200,
            mana_after: 180,
            soul_before: 100,
            soul_after: 100,
            cooldowns_before: Vec::new(),
            cooldowns_after: vec![("spell:fixture_m49".into(), 100_000)],
            caster_digest_before: [11; 32],
            caster_digest_after: [12; 32],
        },
        caster_origin: Some(SourceCasterOrigin {
            actor,
            character_lease_generation: fence.character_lease_generation,
        }),
        operations,
        companion: None,
        direct_companion: None,
    };
    let permit = owner.optional_spell_lane_permit().await.ok_or("field lane")?;
    let mut tx = h.pool.begin().await?;
    let authority = assert_spell_item_authority_in_transaction(
        &mut tx,
        &permit,
        owner.root,
        owner.character,
        owner.holder,
        &fence,
        command,
        native.source_digest(),
    )
    .await
    .map_err(debug)?;
    let outcome = apply_spell_items_in_transaction(
        &mut tx,
        &authority,
        &request,
        &crate::gameplay_transport::world_required_field_guard::player_origin(
            &owner.required_capabilities,
        ),
    )
    .await
    .map_err(debug)?;
    assert!(matches!(outcome, SpellItemTransactionOutcome::Applied(_)));
    tx.commit().await?;
    owner.states.loop_ground.invalidate();
    Ok(())
}
