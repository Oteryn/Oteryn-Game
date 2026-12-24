fn gathering_scenario(
    tool: u16,
    target_id: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
    in_sewers: bool,
    setup: SculptureSetup,
) -> TestResult {
    let full_nested = matches!(
        setup,
        SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::FullBackpackNestedTerrain
    );
    let nested = matches!(
        setup,
        SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::NestedMaterial
            | SculptureSetup::ConfiguredObtain
            | SculptureSetup::NestedTool
    );
    let dropped = matches!(
        setup,
        SculptureSetup::Dropped
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::DroppedIceLostAck
    );
    let carried = nested
        || matches!(
            setup,
            SculptureSetup::Carried
                | SculptureSetup::Offered
                | SculptureSetup::FullBackpackDirectMaterial
        );
    let item_target = carried || dropped;
    let fallback = matches!(
        setup,
        SculptureSetup::FullBackpack
            | SculptureSetup::FullBackpackDirectMaterial
            | SculptureSetup::Overweight
            | SculptureSetup::FullBackpackQuiver
            | SculptureSetup::FullBackpackConfiguredQuiver
    );
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "m09_gathering", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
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
        let water_key = format!("oteryn:item.tibia.i{target_id}");
        let water = water_key.as_str();
        let bag = "oteryn:item.tibia.i2854";
        let tool_key = format!("oteryn:item.tibia.i{tool}");
        let rod = tool_key.as_str();
        // A World reset epoch refuses a later content cutover (0148): activate first, as the
        // World is activated before its first server save.
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let desert = matches!(target_id, 13989 | 13988) && setup != SculptureSetup::AuthoredDesert;
        let lake = matches!(target_id, 4610 | 12558..=12563);
        let deposit = tool == 4178;
        for key in [rod, "oteryn:item.tibia.i3492", "oteryn:item.tibia.i3578"] {
            assert!(
                native.item_policy(key, "definition-r1").is_some(),
                "native fishing profile {key}"
            );
        }
        // Water is a map tile: many waters have only an Item definition, no native profile.
        assert!(
            index
                .definition_ref("Item", water, "definition-r1")
                .is_some(),
            "fishing water definition {water}"
        );
        // Exactly these targets carry no native profile; every other water must keep one.
        assert_eq!(
            native.item_policy(water, "definition-r1").is_none(),
            matches!(target_id, 629 | 4610 | 13988 | 13989 | 21312),
            "fishing target profile {water}"
        );
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let sewer = in_sewers
            && tool == 9306
            && oteryn_gameplay_items::fishing::MECHANICAL_FISHING_WATER.contains(&target_id);
        let baitless_dirty_loot = oteryn_gameplay_items::fishing::WaterFishing::classify(
            tool, target_id, desert, sewer,
        ) == Some(oteryn_gameplay_items::fishing::WaterFishing::DirtyLoot);
        let bait_key = if sewer {
            oteryn_gameplay_items::fishing::NAIL
        } else {
            oteryn_gameplay_items::fishing::WORM
        };
        let (offset_x, offset_y) = if desert {
            (33425, 31523)
        } else if sewer {
            (32736, 31168)
        } else if lake {
            (32608, 32640)
        } else {
            (0, 0)
        };
        let start = crate::map::overlay::TilePos {
            x: offset_x + 6,
            y: offset_y + if lake { 2 } else { 0 },
            floor: if desert {
                -11
            } else if sewer {
                -8
            } else {
                -7
            },
        };
        let alternate = if target_id == oteryn_gameplay_items::fishing::DESERT_FISHING_WATER {
            "oteryn:item.tibia.i13988"
        } else {
            "oteryn:item.tibia.i13989"
        };
        let extra = if setup == SculptureSetup::AuthoredDesert {
            vec![(
                alternate,
                reference(alternate)
                    .ok_or("other desert water state")?
                    .get()
                    - 1,
            )]
        } else {
            Vec::new()
        };
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_states(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (water, reference(water).ok_or("water")?.get() - 1),
            &extra,
        );
        if lake || sewer || desert {
            // Re-anchor the verified fixture at the exact gathering source.
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            let dx = start.x - 6;
            let dy = start.y;
            data.manifest.world.min_x += dx;
            data.manifest.world.max_x += dx;
            data.manifest.world.min_y += dy;
            data.manifest.world.max_y += dy;
            data.manifest.world.floors = vec![start.floor];
            for sector in &mut data.sectors {
                sector.floor = start.floor;
                sector.sx = (sector.sx * 32 + dx) / 32;
                sector.sy = (sector.sy * 32 + dy) / 32;
                for tile in &mut sector.tiles {
                    tile.x += dx;
                    tile.y += dy;
                }
            }
            if desert {
                // The river is ground of the reset day's flowing layer; the authored bed is dry.
                use oteryn_world_bundle::bundle::{
                    Family, PaletteEntry, Sector, Terrain, TerrainKind,
                };
                let terrain = |item: &str| -> TestResult<PaletteEntry> {
                    Ok(PaletteEntry {
                        key: item.replace(":item.", ":terrain."),
                        family: Family::Terrain,
                        id: reference(item).ok_or("desert water state")?.get() - 1,
                        terrain: Some(Terrain {
                            kind: TerrainKind::Ground,
                            walkable: Some(true),
                            ground_speed: Some(200),
                            blocks_projectile: None,
                        }),
                    })
                };
                // As compiled, the layer owns the palette entries of its water and successor.
                let palette = vec![terrain(water)?, terrain(alternate)?];
                let removed = data.manifest.palette.pop();
                assert_eq!(removed.map(|entry| entry.key).as_deref(), Some(water));
                let (at, tile) = data
                    .sectors
                    .iter_mut()
                    .find_map(|sector| {
                        let at = (sector.floor, sector.sx, sector.sy);
                        sector
                            .tiles
                            .iter_mut()
                            .find(|tile| (tile.x, tile.y) == (start.x + 1, start.y))
                            .map(|tile| (at, tile))
                    })
                    .ok_or("projected river tile")?;
                let mut flowing = tile.clone();
                flowing.items.truncate(1);
                flowing.items[0].palette = 0;
                tile.items.truncate(1);
                data.layers.push(oteryn_world_bundle::layers::Layer {
                    key: "river_runs_deep/flowing".into(),
                    palette,
                    sectors: vec![Sector {
                        floor: at.0,
                        sx: at.1,
                        sy: at.2,
                        tiles: vec![flowing],
                    }],
                });
            }
            bytes = oteryn_world_bundle_compiler::bundle::write_with_layers(
                &data.manifest,
                &data.sectors,
                &data.spawns,
                &data.npcs,
                &data.layers,
            )?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        };
        // The production boot policy: an unknown fact blocks and is not pickupable.
        let definitions = |key: &str| {
            let policy = native.item_policy(key, "definition-r1").map(|p| p.record());
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.and_then(|p| p.attributes.blocks_movement),
                blocks_projectile: policy.and_then(|p| p.attributes.blocks_projectile).unwrap_or(true),
                pickupable: policy.is_some_and(|p| matches!(&p.semantics.physical, crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true))),
                door: false,
            })
        };
        let map_revision = boot_pins.map_revision.clone();
        let checked = crate::map::boot::check(bytes, boot_pins).map_err(debug)?;
        let epoch = if desert {
            river_reset(&harness, deps.admitted.world_id, 1, &map_revision).await?
        } else {
            0
        };
        let checked = if desert {
            // The production boot composes the layers of the committed day.
            let day = harness
                .root
                .world_changes(deps.admitted.world_id, epoch)
                .await?
                .ok_or("river day")?;
            assert!(
                day.layers().contains(&"river_runs_deep/flowing"),
                "river day layers {:?}",
                day.layers()
            );
            checked
                .compose_epoch_admitted_layers(epoch, &day.layers(), &day.exit_layers())
                .map_err(debug)?
        } else {
            checked
        };
        let map = checked
            .boot(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                definitions,
            )
            .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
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
                MovementLocalPosition {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = epoch;
        if desert && yield_item.is_some() {
            // A river sandfish also credits its journal quest.
            owner.quest_catalogue = Some(std::sync::Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
        }
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        if lake {
            seed_day(&harness, deps.admitted.world_id, target_id, &map_revision).await?;
        }
        if target_id == 9582 {
            super::item_look_fixtures::seed_main_backpack(&harness, &[(rod, 1)]).await?;
            super::achievement_granters::seed_gathering(&harness).await?;
            return fish_corpse(
                &owner,
                &harness,
                deps.actor,
                fence,
                yield_item.ok_or("corpse payout")?,
            )
            .await;
        }
        let supplies = if item_target {
            (water, 1)
        } else {
            (bait_key, 3)
        };
        let mut entries = vec![(rod, 1), supplies];
        if setup == SculptureSetup::MissingBait {
            assert!(sewer);
            entries = vec![(rod, 1), (oteryn_gameplay_items::fishing::WORM, 3)];
        }
        match setup {
            SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::FullBackpackNestedTerrain => {
                entries.push((bag, 1));
                // Moving an instance target out of the main backpack frees a slot.
                entries.resize(
                    20 + usize::from(item_target),
                    ("oteryn:item.tibia.i3031", 1),
                );
            }
            SculptureSetup::ObtainBag => entries.extend([(bag, 1), (bag, 1)]),
            SculptureSetup::FullBackpackQuiver | SculptureSetup::FullBackpackConfiguredQuiver => {
                entries.push(("oteryn:item.tibia.i35562", 1));
                entries.resize(20, ("oteryn:item.tibia.i3031", 1));
            }
            SculptureSetup::FullBackpack | SculptureSetup::FullBackpackDirectMaterial => {
                entries.resize(20, ("oteryn:item.tibia.i3031", 1))
            }
            SculptureSetup::Overweight => entries.resize(10, ("oteryn:item.tibia.i3578", 100)),
            SculptureSetup::ConfiguredObtain => entries.extend([(bag, 1), (bag, 1)]),
            SculptureSetup::NestedMaterial | SculptureSetup::NestedTool => entries.push((bag, 1)),
            _ => {}
        }
        let source_handle = if (fallback && !carried)
            || matches!(
                setup,
                SculptureSetup::FullBackpackNestedTerrain
                    | SculptureSetup::FullBackpackDirectMaterial
                    | SculptureSetup::ObtainBag
            ) {
            u64::try_from(entries.len())? + 1
        } else {
            3
        };
        let target_handle = if setup == SculptureSetup::FullBackpackDirectMaterial {
            source_handle - 1
        } else {
            2
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        if nested {
            let item = if setup == SculptureSetup::NestedTool {
                71
            } else {
                72
            };
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,placed_transaction_id FROM moved")
                .bind(id(item).as_slice()).bind(id(73).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        if full_nested && !dropped {
            let occupied: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(occupied, 20);
        }
        super::achievement_granters::seed_gathering(&harness).await?;
        let sculpture = match target_id {
            10426 => Some(("marblelous", "marble_madness", 5, yield_item == Some(10429))),
            7441 | 7442 | 7444 | 7445 => {
                Some(("ice_sculptor", "cold_as_ice", 10, after == Some(7446)))
            }
            _ => None,
        };
        if let Some((_, counted, total, _)) = sculpture {
            super::achievement_granters::seed_progress(
                &harness,
                &format!("oteryn:achievement/{counted}"),
                total - 1,
            )
            .await?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation.clone()),
                Some(harness.root.clone()),
            );
        if matches!(
            setup,
            SculptureSetup::ObtainBag
                | SculptureSetup::ConfiguredObtain
                | SculptureSetup::FullBackpackConfiguredQuiver
        ) {
            use oteryn_protocol_oteryn::quick_loot::{
                QuickLootAction, QuickLootCategory, QuickLootRecipient, QuickLootRequest,
                encode_quick_loot_request,
            };
            harness
                .root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18, 98, 607],
            )
            .ok_or("craft and Obtain offers selectable")?;
            let request = |action, recipient, category| QuickLootRequest {
                action,
                corpse: None,
                category,
                recipient: Some(QuickLootRecipient::Container),
                recipient_id: Some(id(recipient)),
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            };
            let mut requests = vec![request(
                QuickLootAction::AssignObtain,
                73,
                (setup == SculptureSetup::ConfiguredObtain)
                    .then_some(QuickLootCategory::Decoration),
            )];
            if setup != SculptureSetup::FullBackpackConfiguredQuiver {
                requests.push(request(QuickLootAction::AssignLoot, 74, None));
            }
            let commands = requests
                .iter()
                .map(|request| {
                    Ok((
                        request.action.command_type(),
                        encode_quick_loot_request(request).map_err(debug)?,
                    ))
                })
                .collect::<TestResult<Vec<_>>>()?;
            let (replies, _) = super::parameter_spell_fixtures::exchange(
                &owner,
                &mut admitted,
                &commands,
                false,
                false,
            )
            .await?;
            assert_eq!(replies.len(), commands.len());
            for ((kind, _), (status, _)) in commands.iter().zip(&replies) {
                assert_eq!(
                    *status,
                    crate::foundation::CommandStatus::Accepted,
                    "quick-loot command {kind}"
                );
            }
        }
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: start.x + 1,
            y: start.y,
            floor: start.floor,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, u8::from(!desert))
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        // The wire helper resolves the current rod handle from the inventory snapshot.
        if dropped {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            let ground = crate::durability::map_item_mint_audit::map_item_spatial_position(
                target_pos.x,
                target_pos.y,
                target_pos.floor,
            );
            sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,$3::text::numeric,$4,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),$5,$6,$7,1 FROM moved")
                .bind(id(72).as_slice()).bind(id(43).as_slice()).bind(fence.scope_ownership_generation.get().to_string())
                .bind(ground).bind(crate::map::overlay::map_revision(map.base()))
                .bind(format!("sha256:{}", native.source_digest().iter().map(|b| format!("{b:02x}")).collect::<String>()))
                .bind(pin.frame_binding().digest().as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            let ground =
                crate::gameplay_transport::loop_move::loop_ground(&owner, map.base(), Some(index))
                    .await
                    .ok_or("ground projection")?;
            assert!(ground.ground_entry(&id(72)).is_some());
            if full_nested {
                let occupied: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(occupied, 20);
            }
        }
        let observer = if setup == SculptureSetup::DroppedIceLostAck {
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
            let session = super::boss_rewards_fixtures::privacy::admit_gameplay_peer(
                &harness,
                &evidence.evidence,
                1,
            )
            .await?;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(session)
            .await?
            .0;
            let peer_fence =
                crate::gameplay_transport::item_fence_of(current).ok_or("observer fence")?;
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let peer = runtime.commit_fresh_session(reservation).map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .initialize_pinned_test_position(peer, at)
                .map_err(debug)?;
            Some((peer, peer_fence))
        } else {
            None
        };
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(3).ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(if item_target {
                MapUseTarget::Item(std::num::NonZeroU64::new(2).ok_or("target handle")?)
            } else {
                MapUseTarget::Object(target.clone())
            }),
            use_with_position: None,
        };
        if setup == SculptureSetup::MissingBait {
            use crate::foundation::CommandStatus;
            use crate::gameplay_transport::item_craft::FISHING_CREDIT_ATTEMPTS;
            use oteryn_protocol_oteryn::refusal_detail::{
                RefusalDetail, split_command_refusal_detail,
            };
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18, 66, 744],
            )
            .ok_or("fishing refusal selection")?;
            let (status, bytes, _) = FISHING_CREDIT_ATTEMPTS
                .scope(std::cell::Cell::new(0), async {
                    let reply = fishing_wire_reply(
                        &owner,
                        &mut admitted,
                        &intent,
                        reference(rod).ok_or("rod")?,
                    )
                    .await?;
                    assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                    Ok::<_, Box<dyn std::error::Error>>(reply)
                })
                .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                split_command_refusal_detail(&bytes).map_err(debug)?.1,
                Some(RefusalDetail::FishingMissingBait)
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                0
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if setup == SculptureSetup::OfferedBait {
            use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
            use crate::gameplay_transport::item_craft::FISHING_CREDIT_ATTEMPTS;

            let binding = owner.runtime.lock().await.binding();
            owner.states.player_trades.seed_offered_for_test(
                binding, admitted.game_session_id,
                crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?, id(72),
            ).ok_or("offered bait fixture")?;
            let command = UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: admitted.continuity.next_command_id,
                item_fence: Some(fence),
            };
            let result = FISHING_CREDIT_ATTEMPTS.scope(std::cell::Cell::new(0), async {
                let result = owner.use_craft(
                    deps.actor, command, intent, Some(ItemKey::Instance(id(71))), None,
                ).await;
                assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                result
            }).await.ok_or("offered bait disposition")?;
            assert_eq!(result.disposition, UseDisposition::Rejected);
            let bait: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
            ).bind(bait_key).fetch_one(&harness.pool).await?;
            assert_eq!(bait, 3);
            let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // A pickup may already be prepared when the tool changes/removes the map item.
        let mut stale_pickup = if target_id == 7441 && !item_target {
            let definition = crate::gameplay_transport::item_look::typed_definition(
                index,
                reference(water).ok_or("ice")?,
            )
            .ok_or("ice definition")?;
            let request = crate::durability::map_item_mint::MapItemMintRequest {
                flat_crate: None,
                key_number: None,
                command: crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(999).map_err(debug)?,
                ),
                base_bundle_digest: map.base().digest(),
                placement_key: crate::map::view::placement_key(target_pos, u8::from(!desert))
                    .ok_or("placement")?,
                reset_epoch: 0,
                item: crate::gameplay_transport::item_ref_admission::generation_item_facts(
                    native,
                    &definition,
                )
                .map_err(debug)?,
                quantity: 1,
                content_revision: format!(
                    "sha256:{}",
                    native
                        .source_digest()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                ),
                ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION
                    .into(),
                sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            };
            Some(
                owner
                    .root
                    .freeze_map_item_mint(owner.character, owner.holder, fence, request)
                    .await
                    .map_err(debug)?,
            )
        } else {
            None
        };
        eprintln!(
            "FIXM09_PG_START tool={tool} target={target_id} after={after:?} yield={yield_item:?}"
        );
        let started = std::time::Instant::now();
        let session = admitted.game_session_id;
        let command_id = admitted.continuity.next_command_id;
        // Resume after a valid prior handle history. The next inventory snapshot issues the
        // carried tool at the third handle, as in the existing fishing fixture. The carried
        // sculpture material is issued the second handle, ahead of the tool.
        let counter = (admitted.continuity.item_view.handle_counter..)
            .take(100_000)
            .find(|counter| {
                if deposit {
                    return true;
                }
                let mut candidate = intent.clone();
                candidate.target = UseTarget::Item(
                    std::num::NonZeroU64::new(counter + source_handle)
                        .unwrap_or(std::num::NonZeroU64::MAX),
                );
                if item_target {
                    candidate.use_with_map_item =
                        std::num::NonZeroU64::new(counter + target_handle).map(MapUseTarget::Item);
                }
                let Ok(actual) = encode_item_use_intent(&candidate) else {
                    return false;
                };
                use sha2::{Digest, Sha256};
                let digest = Sha256::new()
                    .chain_update(b"oteryn.fishing.catch.v1")
                    .chain_update(session.as_bytes())
                    .chain_update(command_id.to_be_bytes())
                    .chain_update(&actual)
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&digest[..16]);
                let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                    &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                        native.source_digest(),
                    ),
                    oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(occurrence),
                    "fishing.catch",
                    0,
                )
                .ok();
                let catch_roll = draw
                    .map(|draw| {
                        u32::try_from(crate::spell::uniform_draw(draw, 1, 100_000)).unwrap_or(0)
                    })
                    .unwrap_or(0);
                let roll = crate::gameplay_transport::item_craft::gathering_roll(
                    native.source_digest(),
                    session,
                    command_id,
                    &actual,
                )
                .unwrap_or(0);
                if matches!(
                    setup,
                    SculptureSetup::SewerShock | SculptureSetup::SewerShockWithPriorOutfit
                ) {
                    return catch_roll > 50_000 && (1..=10_000).contains(&roll);
                }
                if setup == SculptureSetup::SewerMiss {
                    return catch_roll > 50_000 && roll > 10_000;
                }
                // Exercise the wire at a donor-qualified roll outside the old Crystal tiers.
                match (target_id, after, yield_item) {
                    (7442 | 7444 | 7445, Some(_), None) => {
                        return (10_000..=20_000).contains(&roll);
                    }
                    (10426, None, Some(10429)) => return (1_000..=10_000).contains(&roll),
                    (10426, None, Some(10428)) => return (10_001..=26_764).contains(&roll),
                    _ => {}
                }
                if setup == SculptureSetup::AuthoredDesert {
                    let attempt = oteryn_gameplay_items::fishing::authored_desert_catch(
                        tool, target_id, 10, catch_roll, roll,
                    );
                    if !committed {
                        return oteryn_gameplay_items::fishing::catches(10, catch_roll)
                            && roll > 96_000
                            && attempt.is_none();
                    }
                    return attempt.is_some_and(|p| p.after == after && p.yield_item == yield_item);
                }
                use oteryn_gameplay_items::fishing::{self, WaterFishing};
                if baitless_dirty_loot {
                    return crate::gameplay_transport::item_craft::dirty_loot_roll(
                        native.source_digest(),
                        session,
                        command_id,
                        &actual,
                    )
                    .and_then(|roll| WaterFishing::DirtyLoot.catch(target_id, roll))
                    .is_some_and(|attempt| {
                        attempt.after == after
                            && attempt.yield_item == yield_item
                            && !attempt.consumes_bait
                    });
                }
                let attempt = if !sewer
                    && WaterFishing::classify(tool, target_id, false, false)
                        == Some(WaterFishing::MechanicalWater)
                {
                    fishing::catches(10, catch_roll)
                        .then(|| WaterFishing::MechanicalWater.catch(target_id, roll))
                        .flatten()
                } else {
                    fishing::gathering_attempt(tool, target_id, 10, catch_roll, roll)
                };
                if !committed {
                    attempt.is_none()
                } else {
                    attempt.is_some_and(|p| p.after == after && p.yield_item == yield_item)
                }
            })
            .ok_or("deterministic handle history exists")?;
        let mut intent = intent;
        if item_target {
            intent.use_with_map_item =
                std::num::NonZeroU64::new(counter + target_handle).map(MapUseTarget::Item);
        }
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        admitted.continuity.item_view.handle_counter = counter;
        if setup == SculptureSetup::RiverRetired {
            river_reset(&harness, deps.admitted.world_id, epoch + 1, &map_revision).await?;
            assert!(
                owner
                    .root
                    .world_changes(deps.admitted.world_id, epoch)
                    .await?
                    .is_none()
            );
        }
        if setup == SculptureSetup::SewerMiss {
            use crate::gameplay_transport::{
                connection::UseCommand, item_craft::FISHING_CHECKOUT_BARRIER, item_view::ItemKey,
            };
            use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
            use std::sync::Arc;
            use tokio::sync::Notify;

            intent.target = UseTarget::Item(
                std::num::NonZeroU64::new(counter + source_handle).ok_or("source handle")?,
            );
            let outcome = {
                let barrier = Arc::new((Notify::new(), Notify::new()));
                let attempt = owner.use_craft(
                    deps.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    intent,
                    Some(ItemKey::Instance(id(71))),
                    None,
                );
                let mut attempt = std::pin::pin!(
                    FISHING_CHECKOUT_BARRIER.scope(Arc::clone(&barrier), attempt)
                );
                tokio::select! {
                    _ = &mut attempt => return Err("fishing did not reach the mechanical sewer miss".into()),
                    reached = tokio::time::timeout(std::time::Duration::from_secs(5), barrier.0.notified()) => reached?,
                }
                let binding = owner.runtime.lock().await.binding();
                owner.states.player_trades.seed_offered_for_test(
                    binding,
                    session,
                    crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                    id(72),
                ).ok_or("offered bait fixture")?;
                barrier.1.notify_one();
                attempt.await.ok_or("plain sewer miss outcome")?
            };
            assert_eq!(outcome.disposition, UseDisposition::NothingToUse);
            assert_eq!(outcome.refusal_detail, Some(RefusalDetail::FishingNoCatch));
            assert!(owner.states.player_trades.open(session));
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let sewer_shock = matches!(
            setup,
            SculptureSetup::SewerShock | SculptureSetup::SewerShockWithPriorOutfit
        );
        let shock_clock = sewer_shock.then(|| owner.freeze_owner_clock_for_test());
        let before_shock = if sewer_shock {
            Some(
                sewer_shock_replay::prepare(
                    &owner,
                    native,
                    deps.actor,
                    fence,
                    setup == SculptureSetup::SewerShockWithPriorOutfit,
                )
                .await?,
            )
        } else {
            None
        };
        include!("gathering_outcome.rs")
    })
}
