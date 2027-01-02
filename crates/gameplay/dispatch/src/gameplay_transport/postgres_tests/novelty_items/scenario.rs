use super::*;

pub(super) fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let key = case.key();
        let by_definition = matches!(
            case,
            Case::DefinitionLanternOff | Case::DefinitionLanternOn | Case::EquippedLantern
        );
        let origin = case.origin();
        let ground_origin = MovementLocalPosition { x: origin.x - i32::from(case.feroxa()), ..origin };
        let harness =
            Harness::create_with_admission_seed(admin, "novelty_items", true, false).await?;
        super::super::reset();
        prepare_current_session(&harness).await?;
        if case.feroxa() {
            let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
                .fetch_one(&harness.pool).await?;
            eprintln!("QN5_FEROXA_TRAP_POSTGRES_READY version={version}");
        }

        let runtime_root;
        let root = if case == Case::RuntimeRoleTrumpet {
            use sqlx::{ConnectOptions, Connection};
            let mut url = harness.pool.connect_options().to_url_lossy();
            url.query_pairs_mut()
                .append_pair("options", "-c role=oteryn_game_runtime");
            let mut probe = sqlx::PgConnection::connect(url.as_str()).await?;
            let (role, can_update_family): (String, bool) = sqlx::query_as(
                "SELECT current_user::text, has_column_privilege('game_item_instances', 'definition_family', 'UPDATE')",
            )
            .fetch_one(&mut probe)
            .await?;
            assert_eq!(role, "oteryn_game_runtime");
            assert!(!can_update_family);
            probe.close().await?;
            runtime_root = crate::durability::DurabilityRoot::connect_test_runtime(url.as_str())?;
            assert!(runtime_root.maintain_ready_once().await?);
            &runtime_root
        } else {
            &harness.root
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        // The second item in the bundle fixture sits at (7,0,-7), one tile east.
        let oven = if case == Case::MapCarrot { key } else { "oteryn:item.tibia.i2535" };
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (oven, reference(oven).ok_or("oven")?.get() - 1),
        );
        if case.feroxa() || matches!(case, Case::CarriedLanternClue { .. }) {
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            let dx = u16::try_from(origin.x - 6)?;
            let dy = u16::try_from(origin.y)?;
            let floor = -i8::try_from(origin.floor)?;
            let mut grouped = std::collections::BTreeMap::new();
            for sector in data.sectors.drain(..) {
                for mut tile in sector.tiles {
                    tile.x += dx; tile.y += dy; tile.items.truncate(1);
                    grouped.entry((tile.y / 32, tile.x / 32)).or_insert_with(Vec::new).push(tile);
                }
            }
            data.manifest.world.min_x += dx; data.manifest.world.max_x += dx;
            data.manifest.world.min_y += dy; data.manifest.world.max_y += dy;
            data.manifest.world.floors = vec![floor];
            let sectors: Vec<_> = grouped.into_iter().map(|((sy, sx), tiles)|
                oteryn_world_bundle::bundle::Sector { floor, sx, sy, tiles }).collect();
            bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: u16::try_from(origin.x)?,
                    y: u16::try_from(origin.y)?,
                    floor: -i8::try_from(origin.floor)?,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let bundle_room = super::super::rust_lottery_fixtures::bundle_action_room(
            pin.qualified_room(),
            &map,
            deps.admitted.world_id,
            &cells,
        )?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            bundle_room.frame_binding().digest(),
            bundle_room.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                origin,
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.root = root;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&bundle_room));
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        if case == Case::MapCarrot {
            use crate::map::view::MapFacts;
            super::super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;
            let at = crate::map::overlay::TilePos { x: 7, y: 0, floor: -7 };
            let placement = crate::map::view::placement_key(at, 1).ok_or("carrot placement")?;
            let map = owner.bundle_map().ok_or("bundle")?;
            let mut bytes = map.overlay.base().digest().to_vec();
            bytes.extend_from_slice(&placement.to_be_bytes());
            let target = oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: bytes,
                expected_revision: map.facts.object_revision(placement),
            };
            for _ in 0..2 {
                let result = owner.use_event_world_object(deps.actor, UseCommand {
                    game_session_id: fence.game_session_id, command_id: 1, item_fence: Some(fence),
                }, target.clone()).await.map_err(|_| "map carrot")?.ok_or("food handler")?;
                assert_eq!(result.disposition, UseDisposition::Committed);
            }
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_consume_transform_records WHERE source_kind=3 AND source_count=1")
                .fetch_one(&harness.pool).await?, 1);
            assert!(root.read_item_loop_ground(deps.admitted.world_id, deps.admitted.channel_id).await?.is_empty());
            let (_, cues) = owner.observe_sounds(deps.actor, fence.game_session_id, 0).await.ok_or("food cue")?;
            assert_eq!(cues.iter().filter(|event| matches!(event.kind,
                oteryn_protocol_oteryn::presentation::PresentationEventKind::Sound { cue_id: 2803, .. }
            )).count(), 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if case.nested() {
            super::super::item_look_fixtures::seed_main_backpack(&harness, &[(key, 1), (bag, 1)]).await?;
        } else if matches!(case, Case::CarriedLanternClue { has_key: true }) {
            super::super::item_look_fixtures::seed_main_backpack(
                &harness,
                &[(key, 1), ("oteryn:item.tibia.i23733", 1)],
            )
            .await?;
        } else {
            let count = if case == Case::GroundCarrot { 2 } else { 1 };
            super::super::item_look_fixtures::seed_main_backpack(&harness, &[(key, count)]).await?;
        }
        if matches!(case, Case::DefinitionWatchReadFailure | Case::DefinitionLanternBusyWrite) {
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            let reference = reference(key).ok_or("watch definition")?;
            let result = definition_watch_refusal(&owner, admitted, reference, case).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        let used = crate::gameplay_transport::item_look::typed_definition(
            index,
            reference(key).ok_or("source ref")?,
        )
        .ok_or("source definition")?;
        if matches!(
            case,
            Case::DefinitionWatch(_) | Case::CarriedLanternClue { .. }
        ) {
            let watch = matches!(case, Case::DefinitionWatch(_));
            if matches!(case, Case::DefinitionWatch(6091)) {
                let mut states = owner.states.spell_states.lock().await;
                states.enchanting_pending.push((deps.actor, fence.game_session_id));
                assert!(states.has_pending_spell_commit(deps.actor, fence.game_session_id));
            }
            let before = owner.world_clock_utc_ms();
            owner
                .states
                .chat
                .admit(fence.game_session_id, "Item user", owner.owner_now());
            let result = owner
                .use_event_item(
                    deps.actor,
                    UseCommand {
                        game_session_id: fence.game_session_id,
                        command_id: 1,
                        item_fence: Some(fence),
                    },
                    UseIntent {
                        target: if watch {
                            UseTarget::ItemByDefinition(reference(key).ok_or("watch definition")?)
                        } else {
                            UseTarget::Item(std::num::NonZeroU64::MIN)
                        },
                        use_with: None,
                        use_with_map_item: None,
                        use_with_position: None,
                    },
                    (!watch).then_some(ItemKey::Instance(id(71))),
                    false,
                )
                .await
                .map_err(|_| "item USE")?;
            let lines = owner.states.chat.drain(fence.game_session_id);
            match case {
                Case::CarriedLanternClue { has_key } => {
                    assert!(native.item_policy_for_source_id(23733).is_some_and(|policy| policy.record().admission.materializable));
                    let clue = if has_key {
                        "The lantern reveals a hidden door. You have the key to open it."
                    } else {
                        "The lantern reveals a hidden door. You need its key to open it."
                    };
                    assert!(
                        lines.iter().any(|line| matches!(
                            line,
                            oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. }
                            if text == clue
                        )),
                        "{lines:?}"
                    );
                }
                _ => {
                    let clock = crate::world_clock::WorldClockSource::new(
                        crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
                    );
                    let mut times = [before, owner.world_clock_utc_ms()]
                        .into_iter()
                        .flatten()
                        .filter_map(|now| clock.tibian_minute(now));
                    assert!(
                        times.any(|minute| lines.iter().any(|line| matches!(
                            line,
                            oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. }
                            if text.ends_with(&format!("{}:{:02}.", minute / 60, minute % 60))
                        ))),
                        "{lines:?}"
                    );
                }
            }
            assert_eq!(
                result.map(|result| result.disposition),
                Some(UseDisposition::Committed),
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_item_consume_transform_records"
                )
                .fetch_one(&harness.pool)
                .await?,
                i64::from(!watch)
            );
            eprintln!("W19 POSTGRES_CASE_COMPLETED novelty_items case={case:?}");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let seeded = id(71);
        let command_id = if case.nested() { 2 } else { 1 };
        let wanted_voodoo = match case {
            Case::VoodooSuccess | Case::GroundVoodoo => Some(true),
            Case::VoodooFailure => Some(false),
            _ => None,
        };
        let source = if case == Case::DiceStreak {
            (10_000_u32..20_000)
                .map(|nonce| {
                    let mut value = seeded;
                    value[12..].copy_from_slice(&nonce.to_be_bytes());
                    value
                })
                .find(|source| {
                    novelty_items::plan(
                        native,
                        &used,
                        *fence.game_session_id.as_bytes(),
                        command_id,
                        *source,
                    )
                    .is_some_and(|plan| plan.effects["dice_value"] == 6)
                })
                .ok_or("first six fixture")?
        } else if let Some(success) = wanted_voodoo {
            // Keep the first admitted command; choose a valid fixture identity to exercise
            // both exact source probability branches without replacing the real RNG.
            (1_u32..100_000)
                .map(|nonce| {
                    let mut value = seeded;
                    value[12..].copy_from_slice(&nonce.to_be_bytes());
                    value
                })
                .find(|source| {
                    novelty_items::plan(
                        native,
                        &used,
                        *fence.game_session_id.as_bytes(),
                        command_id,
                        *source,
                    )
                    .is_some_and(|plan| plan.effects["achievement"].is_string() == success)
                })
                .ok_or("source outcome")?
        } else {
            seeded
        };
        if source != seeded || case.slot().is_some() || case.ground() || case.nested() {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            if source != seeded {
                sqlx::query("UPDATE game_item_instances SET item_instance_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid").bind(source.as_slice()).bind(seeded.as_slice()).execute(&mut *tx).await?;
                sqlx::query("UPDATE game_item_container_entries SET item_instance_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid").bind(source.as_slice()).bind(seeded.as_slice()).execute(&mut *tx).await?;
            }
            if let Some(slot) = case.slot() {
                sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$5,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(fence.character_id.as_bytes().as_slice()).bind(source.as_slice()).bind(id(42).as_slice()).bind(id(79).as_slice()).bind(slot).execute(&mut *tx).await?;
            }
            if case.nested() {
                sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)")
                    .bind(source.as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).bind(id(79).as_slice()).execute(&mut *tx).await?;
            }
            if case.ground() {
                let target = {
                    let runtime = owner.runtime.lock().await;
                    crate::durability::item_loop_move::LoopGround::from_native_owner(
                        &bundle_room,
                        &runtime,
                        ground_origin,
                        &crate::map::overlay::map_revision(&base),
                    )
                    .map_err(debug)?
                };
                sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).execute(&mut *tx).await?;
                let source_ref = [
                    crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX,
                    id(79).as_slice(),
                ]
                .concat();
                sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,1)")
                    .bind(source.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(&target.spatial_position).bind(source_ref)
                    .bind(&target.map_revision).bind(&target.content_revision).bind(&target.placement_context).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        let mut expected = if case.feroxa() {
            let output = &native.item_policy_for_source_id(22059).ok_or("open trap policy")?.record().production_definition;
            novelty_items::NoveltyPlan {
                recipe: "oteryn:feroxa-silvered-trap.v1".into(),
                outputs: vec![(crate::domain::item_definition::TypedDefinitionRef {
                    family: output.family.clone(), production_key: output.production_key.clone(),
                    revision_ref: output.revision_ref.clone(),
                }, 1)],
                consume_source: true,
                effects: serde_json::json!({
                    "kind":"transform", "source_item_id":22074,
                    "donor":"crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/scripts/quests/grimvale/actions_closed_silvered_trap.lua",
                    "ground":{"x":ground_origin.x,"y":ground_origin.y,"floor":ground_origin.floor},
                    "cues":[{"binding":"canary.appearance:effect/poff","effect_id":3}],
                    "private_speech":false,"require_head":false,"require_player_target":false,
                    "achievement_progress":[],
                }),
            }
        } else if matches!(case, Case::GroundLanternOff | Case::GroundLanternOn) {
            let mut plan = novelty_items::plan(
                native, &used, *fence.game_session_id.as_bytes(), command_id, source,
            ).ok_or("lantern source admitted")?;
            plan.recipe = plan.recipe.replacen("oteryn:novelty-item.", "oteryn:novelty-ground.", 1);
            plan.effects["kind"] = "transform".into();
            plan.effects["ground"] = serde_json::json!({
                "x": ground_origin.x, "y": ground_origin.y, "floor": ground_origin.floor,
            });
            plan
        } else if case.ground() {
            novelty_items::plan_ground(
                native,
                &used,
                *fence.game_session_id.as_bytes(),
                command_id,
                source,
                novelty_items::GroundEffect {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
                false,
            )
            .ok_or("ground source admitted")?
        } else {
            novelty_items::plan(
                native,
                &used,
                *fence.game_session_id.as_bytes(),
                command_id,
                source,
            )
            .ok_or("novelty source admitted")?
        };
        let mut effects: NoveltyEffects = serde_json::from_value(expected.effects.clone())?;
        if case == Case::CharmHeld {
            effects = effects.blessing_already_held().ok_or("charm effects")?;
            expected.effects = serde_json::to_value(&effects)?;
            expected.consume_source = false;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,'oteryn:blessing.the_wisdom_of_solitude','fixture')")
                .bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let before_vitals = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, deps.actor, fence.game_session_id)
                .ok_or("player")?
                .vitals()
        };
        let far_actor = if case == Case::VoodooFarTarget {
            let mut runtime = owner.runtime.lock().await;
            let session = crate::foundation::GameSessionId::decode(&id(67)).map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    other,
                    MovementLocalPosition {
                        x: 10,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            Some(other)
        } else {
            None
        };
        let target = if matches!(
            case,
            Case::VoodooSuccess | Case::VoodooFailure | Case::GroundVoodoo | Case::VoodooFarTarget
        ) {
            let runtime = owner.runtime.lock().await;
            let entities = runtime.visible_entities();
            let me = entities
                .players
                .iter()
                .find(|player| player.actor == far_actor.unwrap_or(deps.actor))
                .ok_or("target player")?;
            Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: me.actor.placement_identity(),
                generation: me.generation,
            })
        } else {
            None
        };
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let capabilities: &[u32] = if case.nested() {
            &[4, 6, 11, 12, 14, 15, 18, 350]
        } else {
            &[4, 6, 11, 12, 15, 18, 350]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                .ok_or("offers")?;
        assert!(admitted.continuity.selected_capabilities.contains(350));
        assert!(!admitted.continuity.selected_capabilities.contains(23));
        let intent = UseIntent {
            target: if by_definition {
                UseTarget::ItemByDefinition(reference(key).ok_or("definition reference")?)
            } else {
                UseTarget::Item(std::num::NonZeroU64::MIN)
            },
            use_with: target,
            use_with_map_item: None,
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if case == Case::PendingLifecycle {
            super::pending::exercise(&owner, &harness, deps.actor, fence, source, intent).await?;
            eprintln!("W19 POSTGRES_CASE_COMPLETED novelty_items case={case:?}");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let expiry = if case.live_trumpet() {
            Some((
                reference("oteryn:item.tibia.i6573").ok_or("played trumpet definition")?,
                reference(key).ok_or("trumpet definition")?,
            ))
        } else {
            None
        };
        let exchange = super::super::rust_lottery_fixtures::exchange_with_visuals(
            &owner,
            admitted,
            command_id,
            &payload,
            if by_definition { None } else { reference(key) },
            expiry,
        )
        .await;
        if case.live_trumpet() {
            let restored: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_spell_item_temporal_receipts r \
                 JOIN game_spell_item_temporal_schedules p USING (item_instance_id) \
                 JOIN game_item_instances i USING (item_instance_id) \
                 WHERE r.custody_kind=2 AND p.definition_production_key='oteryn:item.tibia.i6573' \
                   AND i.definition_production_key='oteryn:item.tibia.i6572' \
                   AND i.state_revision=r.state_revision_before+1",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(
                restored,
                1,
                "source cycle must commit one carried trumpet restoration; wire error: {:?}",
                exchange.as_ref().err()
            );
            let (_, result, _, _) = exchange?;
            assert_eq!(result, UseDisposition::Committed);
            eprintln!("W19 POSTGRES_CASE_COMPLETED novelty_items case={case:?}");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let (mut end, result, actual, wire_cues) = exchange?;
        let current: (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).fetch_one(&harness.pool).await?;
        if case.refused() {
            if case == Case::VoodooWithoutTarget {
                assert_eq!(result, UseDisposition::NoTarget);
            } else if case == Case::VoodooFarTarget {
                assert_eq!(result, UseDisposition::TooFar);
            } else {
                assert_ne!(result, UseDisposition::Committed);
            }
            assert_eq!(current, (1, 1));
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_item_consume_transform_records"
                )
                .fetch_one(&harness.pool)
                .await?,
                0
            );
        } else {
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(
                current,
                if expected.consume_source && !matches!(case, Case::EquippedLantern | Case::GroundCarrot) {
                    (0, 2)
                } else {
                    (1, 1)
                }
            );
            let (recipe, retained, hash_matches): (String, serde_json::Value, bool) = sqlx::query_as("SELECT r.recipe,r.effects,a.envelope_sha256=sha256(a.envelope) AND a.envelope_sha256=r.envelope_sha256 FROM game_item_consume_transform_records r JOIN game_item_audit_outbox a USING(event_id)").fetch_one(&harness.pool).await?;
            assert_eq!(recipe, expected.recipe);
            assert_eq!(retained, expected.effects);
            if matches!(case, Case::GroundLanternOn | Case::DefinitionLanternOn) {
                let cues: serde_json::Value = serde_json::from_str(include_str!(
                    "../../../../../../../tools/content-schema/native-gameplay/spell-cues.json"
                ))?;
                let energy = cues["records"]
                    .as_array()
                    .ok_or("source cue bindings")?
                    .iter()
                    .find(|cue| cue["alias"] == "canary.appearance:effect/energyarea")
                    .ok_or("energy area cue")?;
                assert_eq!(retained["cues"][0]["effect_id"], energy["value"]);
            }
            assert!(hash_matches);
            let durable = harness
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("backpack")?;
            if case.ground() || case.nested() {
                let kind: i32 = sqlx::query_scalar(
                    "SELECT source_kind FROM game_item_consume_transform_records",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(kind, if case.ground() { 3 } else { 4 });
                let rows: Vec<(String, i64)> = if case.ground() {
                    sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.lifecycle=1 ORDER BY g.stack_ordinal").fetch_all(&harness.pool).await?
                } else {
                    sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_instances i JOIN game_item_nested_entries n USING(item_instance_id) WHERE i.lifecycle=1 ORDER BY n.placement_ordinal").fetch_all(&harness.pool).await?
                };
                if case == Case::GroundCarrot {
                    assert_eq!(rows, vec![(key.to_owned(), 1)]);
                } else if expected.consume_source {
                    assert_eq!(
                        rows,
                        expected
                            .outputs
                            .iter()
                            .map(|(definition, count)| (
                                definition.production_key.clone(),
                                i64::from(*count)
                            ))
                            .collect::<Vec<_>>()
                    );
                } else {
                    assert_eq!(rows, vec![(key.to_owned(), 1)]);
                }
                if case.ground() && !rows.is_empty() {
                    let ordinal: i64 =
                        sqlx::query_scalar("SELECT stack_ordinal FROM game_item_ground_locations")
                            .fetch_one(&harness.pool)
                            .await?;
                    assert_eq!(ordinal, 1);
                    assert_eq!(
                        harness
                            .root
                            .read_item_loop_ground(deps.admitted.world_id, deps.admitted.channel_id)
                            .await?
                            .len(),
                        rows.len()
                    );
                }
            } else if case == Case::EquippedLantern {
                let key: String = sqlx::query_scalar("SELECT i.definition_production_key FROM game_item_instances i JOIN game_character_equipment_slots e USING(item_instance_id,world_id) WHERE e.item_instance_id=encode($1,'hex')::uuid AND e.character_id=encode($2,'hex')::uuid AND e.slot=10")
                    .bind(source.as_slice()).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(key, expected.outputs[0].0.production_key);
                assert!(durable.entries.is_empty());
                let (current, stale): (bool, bool) = sqlx::query_as(
                    "SELECT game_ghostsilver_equipped_current(r), EXISTS (
                       SELECT 1 FROM (VALUES
                         (jsonb_build_object('game_session_id',uuidv7())),
                         (jsonb_build_object('audit_context',r.audit_context || '{\"connection_generation\":0}'::jsonb)),
                         (jsonb_build_object('audit_context',r.audit_context || '{\"lease_generation\":0}'::jsonb)),
                         (jsonb_build_object('audit_context',r.audit_context || '{\"scope_generation\":0}'::jsonb))
                       ) overrides(patch)
                       WHERE game_ghostsilver_equipped_current(jsonb_populate_record(r, patch))
                     ) FROM game_item_consume_transform_records r",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert!(current && !stale, "only the current equipped USE has authority");
            } else if expected.consume_source {
                assert_eq!(durable.entries.len(), expected.outputs.len());
                for (entry, (definition, count)) in durable.entries.iter().zip(&expected.outputs) {
                    assert_eq!(&entry.item.definition, definition);
                    assert_eq!(entry.item.quantity, *count);
                }
            }
        }
        let (vitals, first_cues) = {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            assert!(states.pending_item_effects.is_empty());
            let state = states
                .get(&runtime, deps.actor, fence.game_session_id)
                .ok_or("player after")?;
            if case == Case::GroundCarrot {
                assert!(state.conditions.active_at(
                    crate::domain::condition::ConflictKey::FoodRegeneration,
                    owner.owner_now().get(),
                ).is_some());
            }
            if let Some(costume) = &effects.costume {
                assert_eq!(
                    state.conditions.outfit_at(owner.owner_now().get()),
                    Some(costume.look_type)
                );
                if let Some(colours) = costume.colours {
                    let now = owner.owner_now().get();
                    let selection = state.conditions.appearance_at(now).ok_or("coloured disguise")?;
                    assert_eq!(selection.colours, colours);
                    assert!(crate::gameplay_transport::quest_disguise::qualified_carried_disguise(
                        native, costume.look_type, selection,
                    ));
                    let condition = state.conditions
                        .active_at(crate::domain::condition::ConflictKey::Outfit, now)
                        .ok_or("active disguise")?;
                    let expires = condition.started_at() + u64::from(costume.duration_ms) * 1000;
                    assert_eq!(state.conditions.appearance_at(expires - 1), Some(selection));
                    assert!(state.conditions.appearance_at(expires).is_none());
                }
            }
            let vitals = state.vitals();
            let cues = match states.presentations.as_mut() {
                Some(publisher) => publisher
                    .take_for_current_publisher(&runtime)
                    .map_err(debug)?,
                None => Vec::new(),
            };
            (vitals, cues)
        };
        assert!(
            first_cues.is_empty(),
            "item cues use the live presentation journal"
        );
        let (visual_cursor, visuals) = owner
            .observe_sounds(deps.actor, fence.game_session_id, 0)
            .await
            .ok_or("item presentation")?;
        if case == Case::GroundCarrot {
            assert_eq!(visuals.iter().filter(|event| matches!(event.kind,
                oteryn_protocol_oteryn::presentation::PresentationEventKind::Sound { cue_id: 2803, .. }
            )).count(), 1);
        }
        let actual_cues: Vec<_> = visuals
            .iter()
            .filter_map(|event| match event.kind {
                oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect {
                    effect_id,
                    position,
                    ..
                } => Some((effect_id, position)),
                _ => None,
            })
            .collect();
        let position = effects.ground.as_ref().map_or(
            oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 6,
                y: 0,
                floor: 7,
            },
            |ground| oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: ground.x,
                y: ground.y,
                floor: ground.floor.abs(),
            },
        );
        let expected_cues: Vec<_> = effects
            .cues
            .iter()
            .filter(|_| !case.refused())
            .map(|cue| (u32::from(cue.effect_id), position))
            .collect();
        assert_eq!(
            actual_cues, expected_cues,
            "committed donor cues reach the live observer"
        );
        let wire_ids: Vec<_> = wire_cues
            .iter()
            .filter_map(|event| match event.kind {
                oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect {
                    effect_id,
                    position: at,
                    ..
                } => {
                    assert_eq!(at.x, position.x);
                    assert_eq!(at.y, position.y);
                    assert_eq!(at.floor, position.floor.abs());
                    Some(effect_id)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            wire_ids,
            effects
                .cues
                .iter()
                .filter(|_| !case.refused())
                .map(|cue| u32::from(cue.effect_id))
                .collect::<Vec<_>>(),
            "stationary USE sends the committed visuals over the real connection"
        );

        if case == Case::Rocket {
            assert_eq!(vitals.health, before_vitals.health - 10);
        } else if matches!(case, Case::Blackjack | Case::Amulet) {
            assert!(vitals.health >= before_vitals.health && vitals.mana >= before_vitals.mana);
        } else {
            assert_eq!(vitals.health, before_vitals.health);
        }
        if !case.refused() {
            let original = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                end.continuity.selected_capabilities.as_slice(),
                &actual,
            )
            .map_err(debug)?;
            let replay = owner
                .use_event_item(
                    deps.actor,
                    UseCommand {
                        game_session_id: fence.game_session_id,
                        command_id,
                        item_fence: Some(fence),
                    },
                    original,
                    Some(ItemKey::Instance(source)),
                    true,
                )
                .await
                .map_err(|_| "replay unknown")?
                .ok_or("receipt replay")?;
            assert_eq!(replay.disposition, UseDisposition::Committed);
            let (replayed_end, replayed, _) =
                super::super::rust_lottery_fixtures::exchange(&owner, end, command_id, &actual, None, None)
                    .await?;
            end = replayed_end;
            assert_eq!(replayed, UseDisposition::Committed);
            assert!(
                owner
                    .observe_sounds(deps.actor, fence.game_session_id, visual_cursor)
                    .await
                    .ok_or("replay visuals")?
                    .1
                    .iter().all(|event| !matches!(event.kind,
                        oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect { .. }
                            | oteryn_protocol_oteryn::presentation::PresentationEventKind::Sound { cue_id: 2803, .. }
                    )),
                "replay emits no item visual twice"
            );
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states
                        .get(&runtime, deps.actor, fence.game_session_id)
                        .ok_or("replay player")?
                        .vitals(),
                    vitals
                );
                if let Some(publisher) = states.presentations.as_mut() {
                    assert!(
                        publisher
                            .take_for_current_publisher(&runtime)
                            .map_err(debug)?
                            .is_empty(),
                        "historical item replay never publishes deferred presentation"
                    );
                }
            }
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_item_consume_transform_records"
                )
                .fetch_one(&harness.pool)
                .await?,
                1
            );
        }
        if matches!(case, Case::Amulet) {
            // The receipt of the first use is the wait of the second one.
            owner
                .states
                .chat
                .admit(fence.game_session_id, "Item user", owner.owner_now());
            let again = owner
                .use_event_item(
                    deps.actor,
                    UseCommand {
                        game_session_id: fence.game_session_id,
                        command_id: command_id + 1,
                        item_fence: Some(fence),
                    },
                    intent.clone(),
                    Some(ItemKey::Instance(source)),
                    true,
                )
                .await
                .map_err(|_| "tired USE")?
                .ok_or("tired outcome")?;
            assert_eq!(again.disposition, UseDisposition::Exhausted);
            let lines = owner.states.chat.drain(fence.game_session_id);
            assert_eq!(
                lines.iter().any(|line| matches!(
                    line,
                    oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. }
                    if text == "You are tired of the last use of the amulet, you must wait for the recharge."
                )),
                case == Case::Amulet,
                "{lines:?}"
            );
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .pending_item_effects
                    .is_empty()
            );
            let (receipts, held): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_item_consume_transform_records),
                        (SELECT count(*) FROM game_character_equipment_slots e
                          WHERE e.item_instance_id=encode($1,'hex')::uuid AND e.slot=$2)",
            )
            .bind(source.as_slice())
            .bind(case.slot())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!((receipts, held), (1, 1));
        }
        if matches!(case, Case::Charm | Case::CharmHeld | Case::GroundCharm) {
            let held: Vec<(String, bool)> = sqlx::query_as(
                "SELECT b.blessing_key, EXISTS(SELECT 1 FROM game_item_consume_transform_records r WHERE r.event_id::text=b.provenance)
                 FROM game_character_blessings b WHERE b.character_id=encode($1,'hex')::uuid",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_all(&harness.pool)
            .await?;
            assert_eq!(
                held,
                [(
                    "oteryn:blessing.the_wisdom_of_solitude".to_owned(),
                    case != Case::CharmHeld
                )]
            );
        }
        if case.trumpet() {
            let progress: Option<i64> = sqlx::query_scalar(
                "SELECT progress FROM game_character_achievement_progress \
                 WHERE character_id = encode($1,'hex')::uuid \
                   AND achievement_key = 'oteryn:achievement/party_animal'",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_optional(&harness.pool)
            .await?;
            assert_eq!(progress, Some(1), "trumpet use counts once across replay");
            let (duration, delta): (i64, i64) = sqlx::query_as("SELECT p.duration_millis,p.expires_at_unix_ms-r.occurred_at FROM game_spell_item_temporal_schedules p JOIN game_item_consume_transform_records r ON r.transaction_id=p.source_transaction_id").fetch_one(&harness.pool).await?;
            assert_eq!((duration, delta), (4000, 4000));
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    owner.drain_source_item_deadlines().await;
                    if sqlx::query_scalar::<_, i64>(
                        "SELECT count(*) FROM game_spell_item_temporal_receipts",
                    )
                    .fetch_one(&harness.pool)
                    .await?
                        == 1
                    {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                Ok::<_, sqlx::Error>(())
            })
            .await??;
            let key: String = sqlx::query_scalar("SELECT i.definition_production_key FROM game_spell_item_temporal_schedules p JOIN game_item_instances i USING(item_instance_id)").fetch_one(&harness.pool).await?;
            assert_eq!(key, "oteryn:item.tibia.i6572");
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_spell_item_temporal_receipts"
                )
                .fetch_one(&harness.pool)
                .await?,
                1
            );
        }
        if case == Case::DiceStreak {
            let mut admitted = end;
            let earned = || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/number_of_the_beast'",
                )
            };
            assert_eq!(earned().fetch_one(&harness.pool).await?, 0);
            for (command, face) in [(2_u64, 6_u64), (3, 2), (4, 6), (5, 6), (6, 6)] {
                let start = u32::try_from(command)? * 10_000;
                let source = (start..start + 10_000)
                    .map(|nonce| {
                        let mut value = seeded;
                        value[12..].copy_from_slice(&nonce.to_be_bytes());
                        value
                    })
                    .find(|source| {
                        novelty_items::plan(
                            native,
                            &used,
                            *fence.game_session_id.as_bytes(),
                            command,
                            *source,
                        )
                        .is_some_and(|plan| plan.effects["dice_value"] == face)
                    })
                    .ok_or("source dice face fixture")?;
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i5792','definition-r1',1,1,game_character_uuid_v7())")
                    .bind(source.as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,coalesce(max(placement_ordinal),0)+1,game_character_uuid_v7() FROM game_item_container_entries WHERE parent_item_instance_id=encode($4,'hex')::uuid")
                    .bind(source.as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
                let (next, outcome, actual) = super::super::rust_lottery_fixtures::exchange_latest_source(
                    &owner,
                    admitted,
                    command,
                    &payload,
                    reference(key),
                )
                .await?;
                assert_eq!(outcome, UseDisposition::Committed);
                admitted = next;
                let roll: i64 = sqlx::query_scalar("SELECT (effects->>'dice_value')::bigint FROM game_item_consume_transform_records WHERE command_id=$1::bigint")
                    .bind(i64::try_from(command)?).fetch_one(&harness.pool).await?;
                assert_eq!(roll, i64::try_from(face)?);
                assert_eq!(
                    earned().fetch_one(&harness.pool).await?,
                    i64::from(command == 6)
                );
                if command == 6 {
                    let (_, outcome, _) = super::super::rust_lottery_fixtures::exchange(
                        &owner, admitted, command, &actual, None, None,
                    )
                    .await?;
                    assert_eq!(outcome, UseDisposition::Committed);
                }
            }
            assert_eq!(earned().fetch_one(&harness.pool).await?, 1);
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_item_consume_transform_records"
                )
                .fetch_one(&harness.pool)
                .await?,
                6
            );
            let history: Vec<i64> = sqlx::query_scalar("SELECT (effects->>'dice_value')::bigint FROM game_item_consume_transform_records ORDER BY receipt_sequence")
                .fetch_all(&harness.pool).await?;
            assert_eq!(history, [6, 6, 2, 6, 6, 6]);
        }
        eprintln!("W19 POSTGRES_CASE_COMPLETED novelty_items case={case:?}");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
