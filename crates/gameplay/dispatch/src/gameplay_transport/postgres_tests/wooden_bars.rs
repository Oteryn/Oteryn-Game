//! Outdoor bars use the wire's base-object target and the Channel map owner.

use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use crate::map::view::{MapEntryKey, MapFacts, RoofFacts, compose_tile, placement_key};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[test]
fn shipped_wooden_bars_2292_break_and_restore() -> TestResult {
    cut_bar((32809, 32580), (32809, 32581), 2292, 3146, Case::Carried)
}

#[test]
fn shipped_wooden_bars_2295_break_and_restore() -> TestResult {
    cut_bar((33124, 32151), (33123, 32151), 2295, 3145, Case::Carried)
}

#[test]
fn shipped_wooden_bars_2296_break_and_restore() -> TestResult {
    cut_bar((33124, 32151), (33124, 32150), 2296, 3145, Case::Carried)
}

#[test]
fn hotkey_wooden_bars_2292_break_and_restore() -> TestResult {
    cut_bar(
        (32809, 32580),
        (32809, 32581),
        2292,
        3146,
        Case::CarriedHotkey,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Carried,
    EditableTrade,
    CarriedHotkey,
    Equipped,
    EquippedHotkey { carried_copy: bool },
    Odds { weapon: u16, breaks: bool },
    Refusals,
    Variant,
}

#[test]
fn world_wooden_bars_nonconsuming_use_preserves_editable_trade_postgres() -> TestResult {
    cut_bar((33124, 32151), (33123, 32151), 2295, 3145, Case::EditableTrade)
}

#[test]
fn world_wooden_bars_break_with_equipped_weapon_postgres() -> TestResult {
    cut_bar((33124, 32151), (33123, 32151), 2295, 3145, Case::Equipped)
}

#[test]
fn world_wooden_bars_break_with_equipped_hotkey_postgres() -> TestResult {
    for carried_copy in [false, true] {
        cut_bar(
            (33124, 32151),
            (33123, 32151),
            2295,
            3145,
            Case::EquippedHotkey { carried_copy },
        )?;
    }
    Ok(())
}

#[test]
fn world_wooden_bars_use_global_destroy_odds_postgres() -> TestResult {
    for (weapon, breaks) in [
        (3289, false),
        (10389, true),
        (10391, true),
        (14250, true),
        (17828, true),
    ] {
        cut_bar(
            (33124, 32151),
            (33123, 32151),
            2295,
            3145,
            Case::Odds { weapon, breaks },
        )?;
    }
    Ok(())
}

#[test]
fn world_furniture_break_preserves_map_target_refusals_postgres() -> TestResult {
    cut_bar((6, 0), (7, 0), 2295, 3145, Case::Refusals)
}

#[test]
fn world_wooden_bars_break_remaining_crystal_variants_postgres() -> TestResult {
    for (appearance, debris) in [(2291, 3146), (2293, 3145), (2294, 3145)] {
        cut_bar((6, 0), (7, 0), appearance, debris, Case::Variant)?;
    }
    Ok(())
}

fn cut_bar(
    (start_x, start_y): (u16, u16),
    (x, y): (u16, u16),
    appearance: u16,
    debris: u16,
    case: Case,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "wooden_bars", true, false).await?;
        let version: String = sqlx::query_scalar("SHOW server_version")
            .fetch_one(&h.pool)
            .await?;
        eprintln!("POSTGRES_DATABASE_READY wooden_bars_{appearance} version={version}");
        super::reset();
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let start = TilePos {
            x: start_x,
            y: start_y,
            floor: if matches!(case, Case::Refusals | Case::Variant) {
                -7
            } else {
                -8
            },
        };
        let target = TilePos {
            x,
            y,
            floor: start.floor,
        };
        let boot = || {
            if matches!(case, Case::Refusals | Case::Variant) {
                return fixture_world(start, appearance, case, native);
            }
            super::source_world_crop::world(
                TilePos {
                    x: x.min(start_x),
                    y: y.min(start_y),
                    ..start
                },
                TilePos {
                    x: x.max(start_x),
                    y: y.max(start_y),
                    ..start
                },
                start,
                native,
            )
        };
        let map = boot()?;
        super::arena_match_fixtures::fixture::runtime_at(
            &mut deps,
            active,
            &pin,
            &map,
            MovementLocalPosition {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;

        let weapon = match case {
            Case::Odds { weapon, .. } => weapon,
            _ => 3264,
        };
        let sword = format!("oteryn:item.tibia.i{weapon}");
        let hotkey = matches!(case, Case::CarriedHotkey | Case::EquippedHotkey { .. });
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let mut carried = vec![(&*sword, 1)];
        if matches!(case, Case::EditableTrade) {
            carried.push(("oteryn:item.tibia.i3031", 1));
        }
        let equip = matches!(case, Case::Equipped | Case::EquippedHotkey { .. });
        let carry = !equip || matches!(case, Case::EquippedHotkey { carried_copy: true });
        super::item_look_fixtures::seed_main_backpack(&h, if carry { &carried } else { &[] })
            .await?;
        if equip {
            super::arena_match_fixtures::fixture::equip_weapon(&h, &sword).await?;
        }
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(map.frame_binding_digest(deps.admitted.world_id).as_slice())
            .execute(&h.pool).await?;

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 15, 18])
                .ok_or("use and map capabilities")?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;

        let key = placement_key(target, 1).ok_or("bar placement")?;
        let id = *map
            .base()
            .tile(x, y, target.floor)
            .ok_or("bar tile")?
            .ids()
            .get(1)
            .ok_or("bar item")?;
        let current = || {
            map.facts()
                .base_entry(target, 1, id)
                .map(|entry| entry.appearance_id)
        };
        let spell_tile = || {
            cells
                .spell_tiles()
                .lookup(
                    cells.scope(),
                    crate::content::LogicalCell {
                        x: i32::from(x),
                        y: i32::from(y),
                        z: -i32::from(target.floor),
                    },
                )
                .map_err(debug)
        };
        let sword_ref = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", &sword, "definition-r1"))
            .ok_or("sword definition")?;
        let source = if hotkey {
            UseTarget::ItemByDefinition(sword_ref)
        } else {
            UseTarget::Item(std::num::NonZeroU64::MIN)
        };
        let current_source = (!hotkey).then_some(sword_ref);
        let object = |pos, revision| -> TestResult<_> {
            let key = placement_key(pos, 1).ok_or("target placement")?;
            let mut placement = map.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            Ok(WorldObjectTarget {
                placement,
                expected_revision: revision,
            })
        };
        let payload_for = |object| {
            encode_item_use_intent(&UseIntent {
                target: source.clone(),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Object(object)),
                use_with_position: None,
            })
            .map_err(debug)
        };
        let payload = payload_for(object(target, 0)?)?;
        assert_eq!(current(), Some(appearance));
        assert!(!map.enterable(target));
        if matches!(case, Case::Refusals) {
            let mut wrong_map = object(target, 0)?;
            wrong_map.placement[0] ^= 1;
            let wrong_map = payload_for(wrong_map)?;
            let before = admitted;
            for _ in 0..2 {
                let (next, result, _) = super::item_craft_fixtures::exchange(
                    &owner,
                    admitted,
                    before.continuity.next_command_id,
                    &wrong_map,
                    current_source,
                )
                .await?;
                assert_eq!(result, UseDisposition::StaleState);
                assert_eq!(
                    next.continuity.next_command_id,
                    before.continuity.next_command_id + 1
                );
                assert_eq!(
                    next.continuity.server_sequence,
                    (admitted.continuity.server_sequence + 1).max(2),
                );
                admitted = next;
            }
            let hidden = TilePos {
                x: start.x,
                y: 1,
                ..target
            };
            let hidden_key = placement_key(hidden, 1).ok_or("hidden bar placement")?;
            let hidden_facts = map
                .facts()
                .base_entry(hidden, 1, id)
                .ok_or("hidden bar facts")?;
            assert!(map.facts().apply_quest_callback(
                hidden_key,
                0,
                hidden_facts,
                &[hidden_key],
                &[],
                false,
                None,
            ));
            for (pos, expected) in [
                (
                    TilePos {
                        x: start.x - 1,
                        y: 1,
                        ..target
                    },
                    UseDisposition::StaleState,
                ),
                (hidden, UseDisposition::StaleState),
                (target, UseDisposition::NothingToUse),
                (TilePos { y: 1, ..target }, UseDisposition::NothingToUse),
                (TilePos { x: 9, ..target }, UseDisposition::TooFar),
            ] {
                let object = object(pos, 0)?;
                let (next, result, _) = super::item_craft_fixtures::exchange(
                    &owner,
                    admitted,
                    admitted.continuity.next_command_id,
                    &payload_for(object)?,
                    current_source,
                )
                .await?;
                assert_eq!(result, expected, "bar refusal at {pos:?}");
                assert_eq!(
                    map.facts()
                        .object_revision(placement_key(pos, 1).ok_or("bar key")?),
                    if pos == hidden { 1 } else { 0 }
                );
                if pos != hidden {
                    assert!(!map.enterable(pos));
                }
                admitted = next;
            }
            assert_eq!(map.facts().next_movement_decay_time(), None);
            let (transforms, receipts): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_terrain_tool_transforms),
                        (SELECT count(*) FROM game_terrain_tool_receipts)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((transforms, receipts), (0, 0));
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let boot_tile = spell_tile()?;
        assert!(boot_tile.flags().block_solid);
        if let Case::Odds { breaks, .. } = case {
            use crate::content::ReferenceItemField::Known;
            use sha2::{Digest, Sha256};
            let policy = native
                .item_policy(&sword, "definition-r1")
                .ok_or("weapon policy")?;
            let Known(weapon) = &policy.record().semantics.weapon else {
                return Err("missing weapon profile".into());
            };
            let Known(attack) = weapon.attack else {
                return Err("missing weapon attack".into());
            };
            // Test the inclusive boundary of the active weapon profile.
            let roll = u8::try_from(i64::from(attack.0).max(10) + i64::from(!breaks))?;
            let first = admitted.continuity.next_command_id;
            let command = (first..first + 2_000)
                .find(|command| {
                    let occurrence = Sha256::new()
                        .chain_update(b"oteryn.channel.wooden_bars.v1")
                        .chain_update(admitted.game_session_id.as_bytes())
                        .chain_update(command.to_be_bytes())
                        .chain_update(key.to_be_bytes())
                        .finalize();
                    let mut id = [0; 16];
                    id.copy_from_slice(&occurrence[..16]);
                    crate::gameplay_transport::house_destroy::destroy_roll(
                        native.source_digest(),
                        id,
                        "channel.wooden_bars.destroy.roll",
                    ) == Some(roll)
                })
                .ok_or("command with required destroy roll")?;
            use crate::gameplay_transport::connection::UseCommand;
            use crate::gameplay_transport::house_destroy::wooden_bars::{Source, Target};
            // Exercise the fenced Channel owner with the selected roll without
            // changing command continuity on an otherwise fresh connection.
            let result = owner
                .destroy_map_bars(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command,
                        item_fence: admitted.item_fence,
                    },
                    Source::Definition(sword_ref),
                    Target::Object(object(target, 0)?),
                )
                .await
                .ok_or("weapon and bars qualified for destroy roll")?;
            assert_eq!(result.disposition, UseDisposition::Committed);
            assert_eq!(map.facts().object_revision(key), u64::from(breaks));
            assert_eq!(current(), Some(if breaks { debris } else { appearance }));
            assert_eq!(map.enterable(target), breaks);
            assert_eq!(map.facts().next_movement_decay_time().is_some(), breaks);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let mut offered_coin = None;
        if matches!(case, Case::EditableTrade) {
            let backpack = h.root.read_character_backpack(&authority, fence.character_id)
                .await?.ok_or("carried trade items")?;
            let find = |definition: &str| {
                backpack.entries.iter().find(|entry| entry.item.definition.production_key == definition)
                    .map(|entry| entry.item.item_instance_id)
                    .ok_or("trade item")
            };
            let partner = crate::foundation::GameSessionId::decode(&super::fixture::id(92))?;
            let binding = owner.runtime.lock().await.binding();
            let trades = &owner.states.player_trades;
            trades.seed_offered_for_test(binding, admitted.game_session_id, partner, find(&sword)?)
                .ok_or("offered sword")?;
            let (next, disposition, open) = exchange_sampling_trade(
                &owner, admitted, admitted.continuity.next_command_id, &payload, current_source,
            ).await?;
            assert_eq!(disposition, UseDisposition::Rejected);
            assert_eq!(map.facts().object_revision(key), 0);
            assert!(open);
            admitted = next;
            offered_coin = Some((binding, partner, find("oteryn:item.tibia.i3031")?));
        }
        // Advance the owner clock instead of sleeping between weapon rolls.
        let mut last_attempt_started = 0;
        let mut miss_cooled = false;
        for _ in 0..80 {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN)
                .ok_or("clock")?;
            let command = admitted.continuity.next_command_id;
            last_attempt_started = owner.owner_now().get();
            // Each exchange ends its connection, which cancels the trade: offer the coin again.
            if let Some((binding, partner, coin)) = offered_coin {
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(binding, admitted.game_session_id, partner, coin)
                    .ok_or("offered coin")?;
            }
            let (next, result, open) = exchange_sampling_trade(
                &owner,
                admitted,
                command,
                &payload,
                current_source,
            )
            .await?;
            assert_eq!(
                result,
                UseDisposition::Committed,
                "live sword USE_WITH on bar {appearance}"
            );
            admitted = next;
            if offered_coin.is_some() {
                assert!(open);
            }
            if map.facts().object_revision(key) != 0 {
                break;
            }
            if !miss_cooled {
                // A missed roll already started the USE_WITH cooldown: an
                // immediate repeat is exhausted before any roll or map read.
                let command = admitted.continuity.next_command_id;
                let (next, repeat, _) = super::item_craft_fixtures::exchange(
                    &owner,
                    admitted,
                    command,
                    &payload,
                    current_source,
                )
                .await?;
                assert_eq!(
                    repeat,
                    UseDisposition::Exhausted,
                    "repeat after a miss on bar {appearance}"
                );
                assert_eq!(map.facts().object_revision(key), 0);
                admitted = next;
                miss_cooled = true;
            }
        }
        if miss_cooled {
            eprintln!("WOODEN_BARS_MISS_COOLDOWN_CHECKED {appearance}");
        }
        assert_eq!(current(), Some(debris));
        assert_eq!(map.facts().object_revision(key), 1);
        assert!(map.enterable(target));
        assert!(
            !spell_tile()?.flags().block_solid,
            "spell endpoint should open with the bar"
        );
        let broken_stack: Vec<_> = boot_tile
            .top_source_ids()
            .iter()
            .copied()
            .map(|id| {
                if id == u32::from(appearance) {
                    u32::from(debris)
                } else {
                    id
                }
            })
            .collect();
        assert_eq!(spell_tile()?.top_source_ids(), broken_stack);
        let due = map
            .facts()
            .next_movement_decay_time()
            .ok_or("bar decay deadline")?;
        let decay = 120_000_000;
        assert!((last_attempt_started + decay..=owner.owner_now().get() + decay).contains(&due));
        let command = admitted.continuity.next_command_id;
        let (_, stale, _) = super::item_craft_fixtures::exchange(
            &owner,
            admitted,
            command,
            &payload,
            current_source,
        )
        .await?;
        assert_eq!(stale, UseDisposition::StaleState);
        assert_eq!(map.facts().object_revision(key), 1);
        assert_eq!(map.facts().expire_movement_items(due - 1), 0);
        assert!(map.enterable(target));
        let restarted = boot()?;
        assert_eq!(
            restarted
                .facts()
                .base_entry(target, 1, id)
                .map(|entry| entry.appearance_id),
            Some(appearance)
        );
        assert_eq!(restarted.facts().next_movement_decay_time(), None);
        assert!(!restarted.enterable(target));
        assert_eq!(map.facts().expire_movement_items(due), 1);
        assert_eq!(current(), Some(appearance));
        assert_eq!(map.facts().object_revision(key), 2);
        assert!(!map.enterable(target));
        let restored_tile = spell_tile()?;
        assert_eq!(restored_tile.flags(), boot_tile.flags());
        assert_eq!(restored_tile.top_source_ids(), boot_tile.top_source_ids());
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn fixture_world(
    start: TilePos,
    appearance: u16,
    case: Case,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    let bar = format!("oteryn:item.tibia.i{appearance}");
    let bag = "oteryn:item.tibia.i2854";
    let definition = |key| {
        native
            .item_index()?
            .definition_ref("Item", key, "definition-r1")
    };
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, definition(bag).ok_or("bag definition")?.get() - 1),
        (&bar, definition(&bar).ok_or("bar definition")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
    bundle.manifest.palette[0].key = "oteryn:terrain.tibia.i103".into();
    if matches!(case, Case::Refusals) {
        let tiles = &mut bundle.sectors[0].tiles;
        let bar = tiles.last_mut().ok_or("bar tile")?;
        let mut distant = bar.clone();
        distant.x = 9;
        let mut hidden = bar.clone();
        hidden.x = start.x;
        hidden.y = 1;
        let mut unique = bar.clone();
        unique.y = 1;
        unique.items.last_mut().ok_or("unique bar")?.attrs.unique = Some(401);
        bar.items.last_mut().ok_or("action bar")?.attrs.action = Some(101);
        tiles.extend([distant, hidden, unique]);
    }
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)
}

#[test]
fn world_wooden_bars_compiler_collision_matches_restored_state() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "wooden-bars-compiler",
        compiler_collision,
    )
}

fn compiler_collision() -> TestResult {
    use crate::map::boot::BundleCollisionIndexExt;

    let deps = Dependencies::new()?;
    let (controller, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        deps.admitted.world_id,
        None,
    );
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let pos = TilePos {
        x: 33214,
        y: 31489,
        floor: -7,
    };
    let start = TilePos {
        x: pos.x - 1,
        ..pos
    };
    let world = super::source_world_crop::compiled_region(start, pos, start, native)?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("bundle cells".into());
    };
    let map = index.map();
    let cell = crate::content::LogicalCell {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        z: 7,
    };
    let before = compose_tile(world.overlay(), &world.facts().pinned(), pos)
        .map_err(debug)?
        .ok_or("compiled bars tile")?;
    let bar = before
        .entries
        .iter()
        .find(|entry| entry.facts.appearance_id == 2295)
        .ok_or("compiled wooden bars")?;
    let MapEntryKey::Base(key) = bar.source.key() else {
        return Err("base wooden bars".into());
    };
    let lookup = || {
        cells
            .spell_tiles()
            .lookup(cells.scope(), cell)
            .map_err(debug)
    };
    let boot_flags = lookup()?.flags();
    assert!(
        !bar.facts.blocks_projectile,
        "pinned sight flag of the published bars"
    );
    let boot_look_through = RoofFacts::of(Some(&before)).look_through;
    assert!(!world.enterable(pos));
    let broken = map.facts.movement_item_facts(3145).ok_or("bar debris")?;
    assert!(
        map.facts
            .transform_base_item_until(key, 0, bar.facts, broken, 1)
    );
    assert_eq!(lookup()?.top_source_ids(), &[3145]);
    assert!(!lookup()?.flags().block_solid);
    assert_eq!(map.facts.expire_movement_items(1), 1);
    let restored = compose_tile(world.overlay(), &world.facts().pinned(), pos)
        .map_err(debug)?
        .ok_or("restored bars tile")?;
    assert_eq!(
        boot_flags,
        lookup()?.flags(),
        "boot and durable restoration must agree"
    );
    assert_eq!(
        boot_look_through,
        RoofFacts::of(Some(&restored)).look_through
    );
    assert!(!boot_flags.block_projectile);
    assert!(boot_flags.block_solid);
    assert!(boot_look_through);
    assert!(!world.enterable(pos));
    Ok(())
}

/// One exchange, with whether the player's trade was still open when the reply arrived. The
/// fixture then closes the connection, and a closed connection always cancels the trade.
async fn exchange_sampling_trade(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    command_id: u64,
    payload: &[u8],
    current_source: Option<std::num::NonZeroU32>,
) -> TestResult<(
    crate::gameplay_transport::connection::AdmittedSession,
    UseDisposition,
    bool,
)> {
    use std::future::Future;
    let session = admitted.game_session_id;
    let reply_received = tokio::sync::Notify::new();
    let mut replied = std::pin::pin!(reply_received.notified());
    let mut exchange = std::pin::pin!(super::item_craft_fixtures::exchange_with_operands(
        owner,
        admitted,
        command_id,
        payload,
        super::item_craft_fixtures::ExchangeOperands {
            current_source,
            reply_received: Some(&reply_received),
            ..Default::default()
        },
    ));
    let mut open = None;
    // The client reads the reply after the server's turn in a poll, so the server cannot
    // have seen the close yet when this samples.
    let (next, disposition, _) = std::future::poll_fn(|context| {
        let exchanged = exchange.as_mut().poll(context);
        if open.is_none() && replied.as_mut().poll(context).is_ready() {
            open = Some(owner.states.player_trades.open(session));
        }
        exchanged
    })
    .await?;
    Ok((next, disposition, open.ok_or("USE reply was not seen")?))
}
