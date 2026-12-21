impl ComposedFreshAdmission<'_, '_, '_> {
    async fn use_cooking_conversion_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        attempt: &mut CraftAttempt,
    ) -> Option<UseOutcome> {
        let disposition = |d| {
            Some(UseOutcome {
                disposition: d,
                ..UseOutcome::rejected()
            })
        };
        let (Some(fence), Ok(id), Some(native)) = (
            command.item_fence,
            CommandId::new(command.command_id),
            self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay),
        ) else {
            return disposition(UseDisposition::Rejected);
        };
        self.mark_use_receipt(command, Some(super::session_ingress::UseReceipt::Craft));
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(permit) => permit,
            super::CheckoutOutcome::Busy(busy) => {
                attempt.busy = Some(busy);
                return None;
            }
            super::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return disposition(UseDisposition::Rejected);
            }
        };
        let Ok(encoded) = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
        else {
            return disposition(UseDisposition::Rejected);
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let weights = NativeItemWeights(native).for_admission(self);
        let mut request = ItemCraftRequest {
            command: CommandRef::new(command.game_session_id, id),
            source: [0; 16],
            tool: None,
            ingredient: None,
            gathering: None,
            enchanting: None,
            station: None,
            intent: encoded,
        };
        // Replay precedes current handles and custody, including input retirement and reconnect.
        #[cfg(test)]
        if let Ok(Some(barrier)) =
            CRAFT_RECEIPT_BARRIER.try_with(|barrier| barrier.borrow_mut().take())
        {
            barrier.wait().await;
            barrier.wait().await;
        }
        match retry
            .retry_command_guard(async || {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        true,
                    )
                    .await
            })
            .await
        {
            Ok(Some(result)) => {
                if result == UseDisposition::Committed {
                    self.states.loop_ground.invalidate();
                    if intent.use_with_map_item.is_some() {
                        // The craft is committed; a failed wolf projection must not drop its reply.
                        let _ = self
                            .project_thornfire_release(
                                command,
                                request.command,
                                &request.intent,
                                &permit,
                            )
                            .await;
                        drop(permit);
                        self.refresh_terrain_tools().await;
                    }
                }
                return disposition(result);
            }
            Ok(None) => {}
            // Return holder contention to the outer retry after releasing this lane.
            Err(error) => {
                attempt.busy = error.holder_busy();
                if attempt.busy.is_none() {
                    super::command_write::record_prewrite_read_error(&error);
                    return disposition(UseDisposition::Rejected);
                }
                return None;
            }
        }
        let source = match (source, &intent.target) {
            (Some(ItemKey::Instance(source)), _) => Some(source),
            (_, UseTarget::ItemByDefinition(wanted)) if intent.use_with_map_item.is_some() => {
                let index = native.item_index()?;
                let (key, revision) = index.definition_at(*wanted)?;
                if !matches!(key, "oteryn:item.tibia.i12722" | "oteryn:item.tibia.i12819") {
                    return disposition(UseDisposition::StaleState);
                }
                let inventory = match retry_item_use_holder(&retry, async || {
                    self.root
                        .read_item_use_inventory(self.character, self.holder, fence)
                        .await
                })
                .await
                {
                    Ok(inventory) => inventory,
                    Err(ItemUseError::Unavailable(error)) => {
                        attempt.busy = super::checkout_outcome(&error);
                        if attempt.busy.is_none() {
                            return disposition(UseDisposition::Rejected);
                        }
                        return None;
                    }
                    Err(_) => return None,
                };
                inventory
                    .first_unreserved(
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .ok()
            }
            _ => None,
        };
        let Some(source) = source else {
            return disposition(UseDisposition::StaleState);
        };
        request.source = source;
        let mut sculpture_ground = None;
        let mut consecration_feedback = None;
        // Crystal 201189f8 data-global/scripts/actions/other/baking.lua:8-37,49-51 uses a
        // second carried ingredient for dough, chocolate/garlic dough, trays and sugar oat.
        // Resolve its exact current definition here; the durable owner locks and consumes it.
        if let Some(ItemKey::Instance(ingredient)) = target {
            // I11's carried second-ingredient branch is an action in Crystal's baking handler;
            // unlike the other craft owners above, it must not run while dead or casting.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !carried_ingredient_action_allowed(
                states.is_dead(actor),
                states.spell_idle(&runtime, actor, command.game_session_id),
            ) {
                return disposition(UseDisposition::Rejected);
            }
            drop(states);
            drop(runtime);
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let mut carried = inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            let entry = carried
                .clone()
                .find(|entry| entry.item.item_instance_id == ingredient);
            let used = carried.find(|entry| entry.item.item_instance_id == source);
            let crusher = used.filter(|entry| entry.item.definition.production_key == CRUSHER_KEY);
            if let Some(crusher) = crusher {
                if !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
                    || intent.use_with.is_some()
                    || intent.use_with_position.is_some()
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                if entry.is_none() {
                    return disposition(UseDisposition::StaleState);
                }
                request.source = ingredient;
                request.tool = Some(source);
                request.station = Some(crusher.item.definition.clone());
            } else if let Some(entry) = entry {
                let retained_tool = used.filter(|tool| {
                    oteryn_gameplay_items::item_craft::carried_tool_conversion(
                        native,
                        &tool.item.definition,
                        &entry.item.definition,
                    )
                    .is_some()
                });
                if let Some(tool) = retained_tool {
                    request.source = ingredient;
                    request.tool = Some(source);
                    request.station = Some(tool.item.definition.clone());
                } else {
                    consecration_feedback = used.and_then(|used| {
                        sacred_antler_feedback(
                            native,
                            &used.item.definition,
                            &entry.item.definition,
                        )
                    });
                    request.ingredient = Some(ingredient);
                    request.station = Some(entry.item.definition.clone());
                }
            } else {
                let Some(placement) = sculpture_tile(self, actor).await else {
                    return disposition(UseDisposition::Rejected);
                };
                let (Some(index), Some(map)) = (native.item_index(), self.bundle_map()) else {
                    return disposition(UseDisposition::Rejected);
                };
                let ground = match super::loop_move::loop_ground_in_lane(
                    self,
                    &permit,
                    map.overlay.base(),
                    index,
                )
                .await
                {
                    Ok(ground) => ground,
                    Err(super::loop_move::LaneGroundError::HolderBusy(busy)) => {
                        attempt.busy = Some(busy);
                        return None;
                    }
                    Err(super::loop_move::LaneGroundError::Unavailable) => {
                        return disposition(UseDisposition::Rejected);
                    }
                };
                let Some((pos, _)) = ground.ground_entry(&ingredient) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = map.facts.pinned();
                let facts = ground.facts(&facts);
                let tile = view::compose_tile(ground.overlay(), &facts, pos).ok()??;
                let entry = tile
                    .entries
                    .iter()
                    .find(|entry| entry.source.key() == MapEntryKey::Ground(ingredient))?;
                let MapDefinition::Item(reference) = entry.facts.definition else {
                    return None;
                };
                let definition = super::item_look::typed_definition(index, reference)?;
                let tool = inventory
                    .backpack
                    .iter()
                    .flat_map(|b| &b.entries)
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .find(|entry| entry.item.item_instance_id == source)?;
                if !item_id(&tool.item.definition.production_key)
                    .zip(item_id(&definition.production_key))
                    .is_some_and(|(tool, target)| {
                        oteryn_gameplay_items::fishing::is_sculpture(tool, target)
                    })
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let actor_cell = crate::durability::spell_items_abi::decode_ground_cell(
                    &placement.spatial_position,
                )
                .ok()?;
                if actor_cell.z != i32::from(pos.floor)
                    || actor_cell.x.abs_diff(i32::from(pos.x)) > 1
                    || actor_cell.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                if entry.facts.bound
                    || facts.house_tile(pos)
                    || entry.facts.count != 1
                    || entry.facts.sub_type != 0
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                sculpture_ground = Some(GroundSculpture {
                    actor: placement,
                    target: Some(SculptureGroundTarget {
                        position: ground.pickup_cell(&ingredient)?,
                        ordinal: ground.ground_ordinal(&ingredient)?,
                    }),
                });
                request.ingredient = Some(ingredient);
                request.station = Some(definition);
            }
        }
        let (station, map_target) = {
            if let Some(station) = request.station.clone() {
                (Some(station), None)
            } else {
                let mut runtime = self.runtime.lock().await;
                let (Some(index), Some(at)) = (
                    pinned_index(&runtime, self.active_generation),
                    super::bundle_map_position(&mut runtime, self.movement_cells(), actor),
                ) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = at.map.facts.pinned();
                let map = super::world_map::MapViewSource {
                    overlay: &at.map.overlay,
                    facts: &facts,
                    content_generation: at.content_generation,
                    reset_epoch: self.reset_epoch,
                };
                let resolved = match &intent.use_with_map_item {
                    Some(MapUseTarget::Object(object)) => {
                        super::world_map::resolve_map_target(&map, object, |_| None::<()>)
                            .ok()
                            .map(|t| (t.pos, MapEntryKey::Base(t.placement_key)))
                    }
                    Some(MapUseTarget::Item(_)) => target
                        .and_then(|key| super::world_map::resolve_map_handle(&map, key).ok())
                        .and_then(|t| match t {
                            super::world_map::MapHandleTarget::Base {
                                pos, placement_key, ..
                            } => Some((pos, MapEntryKey::Base(placement_key))),
                            _ => None,
                        }),
                    None => None,
                };
                let Some((pos, key)) = resolved else {
                    return disposition(UseDisposition::StaleState);
                };
                if i16::from(pos.floor) != at.at.floor
                    || at.at.x.abs_diff(i32::from(pos.x)) > 1
                    || at.at.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                let Ok(Some(tile)) = view::compose_tile(&at.map.overlay, &facts, pos) else {
                    return disposition(UseDisposition::Rejected);
                };
                let Some(entry) = tile.entries.iter().find(|e| e.source.key() == key) else {
                    return disposition(UseDisposition::Rejected);
                };
                let site = oteryn_gameplay_world_change::fishing::site_for_appearance(
                    entry.facts.appearance_id,
                )
                .filter(|site| {
                    entry.facts.appearance_id == site.water
                        || matches!(entry.facts.definition, MapDefinition::Terrain(_))
                        || matches!(key, MapEntryKey::Base(key) if site.admits_placement(key))
                });
                if let Some(site) = site
                    && (entry.facts.appearance_id != site.water
                        || at.map.overlay.base().layer_epoch() != Some(self.reset_epoch)
                        || !at
                            .map
                            .overlay
                            .base()
                            .active_layers()
                            .iter()
                            .any(|layer| site.admits_layer(layer))
                        || !matches!(key, MapEntryKey::Base(key) if site.admits_placement(key)))
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let map_target = (
                    key,
                    facts.object_revision(match key {
                        MapEntryKey::Base(k) => k,
                        _ => return disposition(UseDisposition::Rejected),
                    }),
                    entry.facts.bound
                        || facts.house_tile(pos)
                        || entry.facts.count != 1
                        || entry.facts.sub_type != 0,
                    pos,
                    site,
                );
                let definition = match entry.facts.definition {
                    MapDefinition::Item(reference) => {
                        let Some(definition) = super::item_look::typed_definition(index, reference)
                        else {
                            return disposition(UseDisposition::Rejected);
                        };
                        Some(definition)
                    }
                    MapDefinition::Terrain(_) if entry.facts.appearance_id == 13989 => {
                        Some(TypedDefinitionRef {
                            family: "Terrain".into(),
                            production_key: "oteryn:item.tibia.i13989".into(),
                            revision_ref: "definition-r1".into(),
                        })
                    }
                    MapDefinition::Terrain(_)
                        if entry.facts.appearance_id
                            == oteryn_gameplay_world_change::phase::BOG =>
                    {
                        Some(TypedDefinitionRef {
                            family: "Terrain".into(),
                            production_key: "oteryn:item.tibia.i12721".into(),
                            revision_ref: "definition-r1".into(),
                        })
                    }
                    _ if site.is_some() => None,
                    _ => return disposition(UseDisposition::NothingToUse),
                };
                (definition, Some(map_target))
            }
        };
        request.station = station;
        let fishing_site = map_target.and_then(|(_, _, _, _, site)| site);
        use oteryn_gameplay_world_change::contribution::{CORPSE, LakeState};
        let in_lake = map_target.is_some_and(|(_, _, invalid, pos, _)| {
            !invalid && LakeState::contains(pos.x, pos.y, pos.floor)
        });
        let lake_target = request
            .station
            .as_ref()
            .and_then(|s| item_id(&s.production_key));
        let dirty_water = lake_target.is_some_and(|id| (12558..=12563).contains(&id));
        let spent_water = lake_target.is_some_and(|id| (12558..=12560).contains(&id));
        let mut deposit = false;
        use oteryn_gameplay_items::fishing::{self, WaterFishing};
        let sewer_water = lake_target
            .zip(map_target)
            .is_some_and(|(id, (_, _, _, pos, _))| {
                fishing::is_yalahar_sewer_water(id, pos.x, pos.y, pos.floor)
            });
        let mut water_fishing = None;
        // Fishing is the same durable consume/mint owner as cooking, but keeps the rod and
        // consumes a worm only after the skill-scaled catch succeeds.
        if let Some((MapEntryKey::Base(key), revision, invalid, target_pos, site)) = map_target
            && (site.is_some()
                || dirty_water
                || sewer_water
                || request
                    .station
                    .as_ref()
                    .is_some_and(|s| oteryn_gameplay_items::fishing::is_water(&s.production_key)))
        {
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let entries = inventory
                .backpack
                .iter()
                .flat_map(|b| &b.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            deposit = in_lake
                && (dirty_water || lake_target == Some(LakeState::Clean.water()))
                && entries.clone().any(|entry| {
                    entry.item.item_instance_id == source
                        && entry.item.definition.production_key == CORPSE
                });
            if !deposit {
                if invalid || (in_lake && lake_target == Some(LakeState::Clean.water())) {
                    return disposition(UseDisposition::NothingToUse);
                }
                let Some(rod) = entries
                    .clone()
                    .find(|entry| entry.item.item_instance_id == source)
                    .and_then(|entry| item_id(&entry.item.definition.production_key))
                else {
                    return disposition(UseDisposition::NothingToUse);
                };
                // A plain rod still draws the baitless table from stinking spent water.
                let baitless = site.is_none() && rod == 3483 && lake_target == Some(12560);
                if spent_water && !baitless {
                    return disposition(UseDisposition::NothingToUse);
                }
                let target_id = site.map(|site| site.water).or(lake_target)?;
                let projected_desert = if matches!(
                    target_id,
                    fishing::DESERT_FISHING_WATER | fishing::DESERT_FISHING_SPENT
                ) {
                    let pos = (target_pos.x, target_pos.y, target_pos.floor.checked_neg()?);
                    let day = self
                        .root
                        .world_changes(self.world_id, self.reset_epoch)
                        .await
                        .ok()?;
                    if self.reset_epoch != 0 && day.is_none() {
                        return disposition(UseDisposition::NothingToUse);
                    }
                    day.is_some_and(|day| {
                        day.recipes.owns_tile_entry(
                            "river_runs_deep",
                            pos,
                            fishing::DESERT_FISHING_WATER,
                        )
                    })
                } else {
                    false
                };
                let mode = if site.is_some() && rod == 3483 {
                    Some(WaterFishing::Ordinary)
                } else if site.is_some() || (dirty_water && !in_lake && rod != 9306 && !baitless) {
                    None
                } else {
                    WaterFishing::classify(rod, target_id, projected_desert, sewer_water)
                };
                let Some(mode) = mode.filter(|mode| *mode != WaterFishing::Spent) else {
                    return disposition(UseDisposition::NothingToUse);
                };
                if (site.is_some() || mode != WaterFishing::Ordinary)
                    && self.bundle_map().is_none_or(|map| {
                        map.facts.terrain_tool_action(key) != Some(None)
                            || !map.facts.quest_callback_capacity(key, revision, 0)
                    })
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let fish_refusal = |reason| {
                    Some(UseOutcome {
                        disposition: UseDisposition::NothingToUse,
                        refusal_detail: Some(reason),
                        ..UseOutcome::rejected()
                    })
                };
                if mode == WaterFishing::DirtyLoot {
                    // No bait, skill roll or training: the rod stays the source.
                    let runtime = self.runtime.lock().await;
                    let states = self.states.spell_states.lock().await;
                    if !self
                        .states
                        .player_trades
                        .physical(command.game_session_id, Some(source))
                        || runtime.owner_fence().is_err()
                        || runtime.binding().runtime_scope() != fence.runtime_scope
                        || runtime.binding().scope_generation() != fence.scope_ownership_generation
                        || !runtime
                            .player_control_facts(actor, command.game_session_id)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                        || states.is_dead(actor)
                        || !states.spell_idle(&runtime, actor, command.game_session_id)
                    {
                        return disposition(UseDisposition::Rejected);
                    }
                    water_fishing = Some(mode);
                } else {
                    let bait = mode.bait();
                    let Some(consumable) = entries
                        .clone()
                        .find(|entry| entry.item.definition.production_key == bait)
                        .map(|entry| entry.item.item_instance_id)
                    else {
                        return fish_refusal(RefusalDetail::FishingMissingBait);
                    };
                    if !self
                        .states
                        .player_trades
                        .physical_items(command.game_session_id, [Some(source), Some(consumable)])
                    {
                        return disposition(UseDisposition::Rejected);
                    }
                    let now = self.owner_now().get();
                    let skill = {
                        let runtime = self.runtime.lock().await;
                        let states = self.states.spell_states.lock().await;
                        if runtime.owner_fence().is_err()
                            || runtime.binding().runtime_scope() != fence.runtime_scope
                            || runtime.binding().scope_generation()
                                != fence.scope_ownership_generation
                            || !runtime
                                .player_control_facts(actor, command.game_session_id)
                                .is_ok_and(|facts| facts.control_loss.is_none())
                            || states.is_dead(actor)
                            || !states.spell_idle(&runtime, actor, command.game_session_id)
                        {
                            return disposition(UseDisposition::Rejected);
                        }
                        states
                            .get(&runtime, actor, command.game_session_id)
                            .and_then(|state| state.live_skill(SkillFamily::Fishing.index(), now))
                            .and_then(|value| u16::try_from(value).ok())
                            .unwrap_or(10)
                    };
                    let rolls = fishing_rolls(
                        native.source_digest(),
                        command.game_session_id,
                        command.command_id,
                        &request.intent,
                    )?;
                    let caught = fishing::catches(skill, rolls.catch);
                    if !caught && mode == WaterFishing::MechanicalSewer {
                        use oteryn_gameplay_items::fishing::{
                            MechanicalSewerAttempt, mechanical_sewer_attempt,
                        };
                        let shock_roll = gathering_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                        .div_ceil(1000);
                        let shocked =
                            mechanical_sewer_attempt(target_id, true, true, false, shock_roll)
                                == MechanicalSewerAttempt::Shocked;
                        let runtime = self.runtime.lock().await;
                        let mut states = self.states.spell_states.lock().await;
                        if !self.states.player_trades.physical_items(
                            command.game_session_id,
                            [Some(source), Some(consumable)],
                        ) || runtime.owner_fence().is_err()
                            || runtime.binding().runtime_scope() != fence.runtime_scope
                            || runtime.binding().scope_generation()
                                != fence.scope_ownership_generation
                            || !runtime
                                .player_control_facts(actor, command.game_session_id)
                                .is_ok_and(|facts| facts.control_loss.is_none())
                            || states.is_dead(actor)
                            || !states.spell_idle(&runtime, actor, command.game_session_id)
                            || shocked
                                && !runtime
                                    .bound_attacker_lease(actor, command.game_session_id)
                                    .is_ok_and(|lease| {
                                        lease.character_id().as_bytes()
                                            == fence.character_id.as_bytes()
                                            && lease.generation()
                                                == fence.character_lease_generation
                                    })
                        {
                            return disposition(UseDisposition::Rejected);
                        }
                        let map = self.bundle_map()?;
                        if !map.facts.quest_callback_capacity(key, revision, 0) {
                            return disposition(UseDisposition::StaleState);
                        }
                        if shocked {
                            states.apply_mechanical_fishing_shock(
                                &runtime,
                                actor,
                                command.game_session_id,
                                self.owner_now().get(),
                            )?;
                        }
                        map.facts.emit_movement_effect(target_pos, 2); // CONST_ME_LOSEENERGY
                        if shocked {
                            map.facts.emit_movement_effect(target_pos, 12); // CONST_ME_ENERGYHIT
                            self.states.chat.publish_quest_speech(
                                &runtime,
                                actor,
                                command.game_session_id,
                                "Yikes! That DID hurt!",
                            );
                        }
                    }
                    attempt.fishing_try = Some(Arc::new(FishingTry {
                        at: now,
                        credited: AtomicBool::new(false),
                    }));
                    if !caught {
                        return fish_refusal(RefusalDetail::FishingNoCatch);
                    }
                    request.tool = Some(source);
                    request.source = consumable;
                    water_fishing = Some(mode);
                    #[cfg(test)]
                    if let Ok(barrier) = FISHING_CHECKOUT_BARRIER.try_with(std::sync::Arc::clone) {
                        barrier.0.notify_one();
                        barrier.1.notified().await;
                    }
                }
            }
        }
        let inventory = match attempt.inventory(
            self.root
                .checkout_item_use_inventory(self.character, self.holder, fence)
                .await,
        ) {
            Ok(inventory) => inventory,
            Err(error) => return error.use_outcome(),
        };
        let tool = inventory
            .backpack
            .iter()
            .flat_map(|b| &b.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == source);
        let target_id = fishing_site.map(|site| site.water).or_else(|| {
            request
                .station
                .as_ref()
                .and_then(|s| item_id(&s.production_key))
        });
        let tool_id = tool.and_then(|entry| item_id(&entry.item.definition.production_key));
        if let Some((MapEntryKey::Base(key), revision, invalid, position, _)) = map_target
            && let (Some(tool), Some(tool_id), Some(target_id)) = (tool, tool_id, target_id)
            && let Some(attempt) = deposit
                .then_some(oteryn_gameplay_items::fishing::GatheringAttempt {
                    after: None,
                    yield_item: None,
                    consumes_bait: true,
                })
                .or_else(|| thornfire::attempt(position, tool_id, target_id))
                .or_else(|| {
                    oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id)
                })
                .or_else(|| {
                    let yield_roll = if water_fishing == Some(WaterFishing::DirtyLoot) {
                        dirty_loot_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                    } else {
                        gathering_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                    };
                    if let Some(site) = fishing_site {
                        Some(oteryn_gameplay_items::fishing::GatheringAttempt {
                            after: Some(site.spent),
                            yield_item: site.yield_item(yield_roll),
                            consumes_bait: true,
                        })
                    } else {
                        match water_fishing {
                            Some(mode) => mode.catch(target_id, yield_roll),
                            None if matches!(tool_id, 3483 | 9306) => None,
                            None => {
                                fishing::gathering_attempt(tool_id, target_id, 10, 1, yield_roll)
                            }
                        }
                    }
                })
        {
            let seed_attempt =
                oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id);
            if invalid {
                return disposition(UseDisposition::NothingToUse);
            }
            let map = self.bundle_map()?;
            if map.facts.terrain_tool_action(key) != Some(None)
                || !map.facts.quest_callback_capacity(key, revision, 0)
            {
                return disposition(UseDisposition::NothingToUse);
            }
            if seed_attempt.is_some() {
                let after = attempt.after?;
                let appearances = std::iter::once(u32::from(after)).chain(
                    oteryn_gameplay_items::event_planting::planting_decays(after)
                        .into_iter()
                        .map(|(state, _)| state),
                );
                for appearance in appearances {
                    let appearance = u16::try_from(appearance).ok()?;
                    if map
                        .facts
                        .quest_callback_replacement(key, appearance)
                        .is_none()
                    {
                        return disposition(UseDisposition::NotPossible);
                    }
                }
            }
            let fishing_credit = if let Some(site) = fishing_site {
                if map
                    .facts
                    .quest_callback_replacement(key, site.spent)
                    .is_none()
                    || map
                        .facts
                        .quest_callback_replacement(key, site.water)
                        .is_none()
                {
                    return disposition(UseDisposition::NotPossible);
                }
                if attempt.yield_item.is_some() {
                    let catalogue = self.quest_catalogue.as_ref()?;
                    Some(
                        crate::durability::item_craft::FishingQuestCredit::from_catalogue(
                            site, catalogue,
                        )?,
                    )
                } else {
                    None
                }
            } else {
                None
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            request.gathering = Some(crate::durability::item_craft::GatheringCraft {
                scope: crate::durability::terrain_tool::TerrainScope {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_generation: native.source_digest(),
                    reset_epoch: i64::try_from(self.reset_epoch).ok()?,
                },
                mutation: crate::durability::terrain_tool::TerrainMutation {
                    quest_catalogue: None,
                    tool: source,
                    tool_key: tool.item.definition.production_key.clone(),
                    tool_revision: tool.item.definition.revision_ref.clone(),
                    placement,
                    expected_revision: i64::try_from(revision).ok()?,
                    before: u32::from(target_id),
                    after: attempt.after.map_or(0, u32::from),
                    // Crystal items.xml:18875-18881: only spent hole 7237 decays;
                    // the open 7236 made by a pick has no duration/decayTo.
                    decay: if let Some(site) = fishing_site {
                        vec![(u32::from(site.water), site.decay_ms)]
                    } else if let Some(mode) = water_fishing {
                        mode.decay(target_id)
                    } else if seed_attempt.is_some() {
                        oteryn_gameplay_items::event_planting::planting_decays(attempt.after?)
                    } else {
                        Vec::new()
                    },
                },
                attempt,
                fishing_credit,
            });
        }
        let terrain_marble_yield = request
            .gathering
            .as_ref()
            .is_some_and(|g| g.mutation.before == 10426 && g.attempt.yield_item.is_some());
        let carried_marble_yield = sculpture_ground.is_none()
            && request.ingredient.is_some()
            && target_id == Some(10426)
            && tool_id.is_some_and(|tool| {
                gathering_roll(
                    native.source_digest(),
                    command.game_session_id,
                    command.command_id,
                    &request.intent,
                )
                .and_then(|roll| {
                    oteryn_gameplay_items::fishing::gathering_attempt(tool, 10426, 10, 1, roll)
                })
                .is_some_and(|attempt| attempt.yield_item.is_some())
            });
        if terrain_marble_yield || carried_marble_yield {
            let placement = sculpture_tile(self, actor).await;
            if terrain_marble_yield && placement.is_none() {
                return None;
            }
            sculpture_ground = placement.map(|actor| GroundSculpture {
                actor,
                target: None,
            });
        }
        if !self.states.player_trades.physical_items(
            command.game_session_id,
            [
                Some(source),
                request.ingredient,
                request.tool,
                Some(request.source),
            ],
        ) {
            return disposition(UseDisposition::Rejected);
        }
        // Invalidate even when the write's reply is lost or the task is
        // cancelled. The next projection waits for the physical owner.
        let ground_change = sculpture_ground
            .as_ref()
            .map(|_| self.states.loop_ground.sculpture_change());
        let fishing_credit = request
            .gathering
            .as_ref()
            .is_some_and(|g| g.fishing_credit.is_some());
        let mut revision = if fishing_credit {
            Some(self.revision_sequencer.acquire(fence.character_id).await)
        } else {
            None
        };
        if let Some(attempt) = &attempt.fishing_try
            && !self.bind_use_receipt_owner(
                command,
                Some(super::session_ingress::UseReceipt::Fishing(Arc::clone(
                    attempt,
                ))),
            )
        {
            return disposition(UseDisposition::Rejected);
        }
        let write = retry_busy(&retry, async || {
            if let Some(ground) = sculpture_ground.clone() {
                self.root
                    .craft_item_on_ground(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        ground,
                    )
                    .await
            } else {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        false,
                    )
                    .await
            }
        });
        #[cfg(test)]
        let write = test_event_craft_writer(write);
        let result = write.await;
        if let Some(slot) = &mut revision {
            slot.observe_endgame_progression();
            if result.is_err() {
                self.schedule_quest_refresh(command.game_session_id);
            }
        }
        drop(revision);
        if let Err(error) = &result
            && super::checkout_outcome(error).is_some()
        {
            attempt.busy = error.holder_busy().or(attempt.busy);
            return None;
        }
        let result = write_disposition(result).ok()?;
        drop(ground_change);
        if result == UseDisposition::Committed
            && request
                .gathering
                .as_ref()
                .is_some_and(|g| g.mutation.tool_key == "oteryn:item.tibia.i12722")
        {
            // The craft is committed; a failed wolf projection must not drop its reply.
            let _ = self
                .project_thornfire_release(command, request.command, &request.intent, &permit)
                .await;
        }
        drop(permit);
        if result == UseDisposition::Committed {
            if water_fishing == Some(WaterFishing::MechanicalSewer)
                && let Some((_, _, _, target_pos, _)) = map_target
                && let Some(map) = self.bundle_map()
            {
                map.facts.emit_movement_effect(target_pos, 2); // CONST_ME_LOSEENERGY
            }
            if let Some((line, effect)) = consecration_feedback {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, line);
                let runtime = self.runtime.lock().await;
                if let Some(map) = self.bundle_map()
                    && runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok()
                    && let Ok(position) = runtime.read_actor_position(actor)
                    && let Some(tile) = super::quest_callbacks::native(position.position())
                {
                    map.facts.emit_movement_effect(tile, effect);
                }
            }
            self.refresh_terrain_tools().await;
            if fishing_credit {
                self.refresh_quest_session(command.game_session_id, false)
                    .await;
            }
        }
        disposition(result)
    }
}
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cooking_conversion_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        attempt: &mut CraftAttempt,
    ) -> Option<UseOutcome> {
        let disposition = |d| {
            Some(UseOutcome {
                disposition: d,
                ..UseOutcome::rejected()
            })
        };
        let (Some(fence), Ok(id), Some(native)) = (
            command.item_fence,
            CommandId::new(command.command_id),
            self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay),
        ) else {
            return disposition(UseDisposition::Rejected);
        };
        self.mark_use_receipt(
            command,
            Some(super::super::session_ingress::UseReceipt::Craft),
        );
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            super::super::CheckoutOutcome::Acquired(permit) => permit,
            super::super::CheckoutOutcome::Busy(busy) => {
                attempt.busy = Some(busy);
                return None;
            }
            super::super::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return disposition(UseDisposition::Rejected);
            }
        };
        let Ok(encoded) = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
        else {
            return disposition(UseDisposition::Rejected);
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let weights = NativeItemWeights(native).for_admission(self);
        let mut request = ItemCraftRequest {
            command: CommandRef::new(command.game_session_id, id),
            source: [0; 16],
            tool: None,
            ingredient: None,
            gathering: None,
            enchanting: None,
            station: None,
            intent: encoded,
        };
        // Replay precedes current handles and custody, including input retirement and reconnect.
        #[cfg(test)]
        if let Ok(Some(barrier)) =
            CRAFT_RECEIPT_BARRIER.try_with(|barrier| barrier.borrow_mut().take())
        {
            barrier.wait().await;
            barrier.wait().await;
        }
        match retry
            .retry_command_guard(async || {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        true,
                    )
                    .await
            })
            .await
        {
            Ok(Some(result)) => {
                if result == UseDisposition::Committed {
                    self.states.loop_ground.invalidate();
                    if intent.use_with_map_item.is_some() {
                        // The craft is committed; a failed wolf projection must not drop its reply.
                        let _ = self
                            .project_thornfire_release(
                                command,
                                request.command,
                                &request.intent,
                                &permit,
                            )
                            .await;
                        drop(permit);
                        self.refresh_terrain_tools().await;
                    }
                }
                return disposition(result);
            }
            Ok(None) => {}
            // Return holder contention to the outer retry after releasing this lane.
            Err(error) => {
                attempt.busy = error.holder_busy();
                if attempt.busy.is_none() {
                    super::super::command_write::record_prewrite_read_error(&error);
                    return disposition(UseDisposition::Rejected);
                }
                return None;
            }
        }
        let source = match (source, &intent.target) {
            (Some(ItemKey::Instance(source)), _) => Some(source),
            (_, UseTarget::ItemByDefinition(wanted)) if intent.use_with_map_item.is_some() => {
                let index = native.item_index()?;
                let (key, revision) = index.definition_at(*wanted)?;
                if !matches!(key, "oteryn:item.tibia.i12722" | "oteryn:item.tibia.i12819") {
                    return disposition(UseDisposition::StaleState);
                }
                let inventory = match retry_item_use_holder(&retry, async || {
                    self.root
                        .read_item_use_inventory(self.character, self.holder, fence)
                        .await
                })
                .await
                {
                    Ok(inventory) => inventory,
                    Err(ItemUseError::Unavailable(error)) => {
                        attempt.busy = super::super::checkout_outcome(&error);
                        if attempt.busy.is_none() {
                            return disposition(UseDisposition::Rejected);
                        }
                        return None;
                    }
                    Err(_) => return None,
                };
                inventory
                    .first_unreserved(
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .ok()
            }
            _ => None,
        };
        let Some(source) = source else {
            return disposition(UseDisposition::StaleState);
        };
        request.source = source;
        let mut sculpture_ground = None;
        let mut consecration_feedback = None;
        // Crystal 201189f8 data-global/scripts/actions/other/baking.lua:8-37,49-51 uses a
        // second carried ingredient for dough, chocolate/garlic dough, trays and sugar oat.
        // Resolve its exact current definition here; the durable owner locks and consumes it.
        if let Some(ItemKey::Instance(ingredient)) = target {
            // I11's carried second-ingredient branch is an action in Crystal's baking handler;
            // unlike the other craft owners above, it must not run while dead or casting.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !carried_ingredient_action_allowed(
                states.is_dead(actor),
                states.spell_idle(&runtime, actor, command.game_session_id),
            ) {
                return disposition(UseDisposition::Rejected);
            }
            drop(states);
            drop(runtime);
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let mut carried = inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            let entry = carried
                .clone()
                .find(|entry| entry.item.item_instance_id == ingredient);
            let used = carried.find(|entry| entry.item.item_instance_id == source);
            let crusher = used.filter(|entry| entry.item.definition.production_key == CRUSHER_KEY);
            if let Some(crusher) = crusher {
                if !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
                    || intent.use_with.is_some()
                    || intent.use_with_position.is_some()
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                if entry.is_none() {
                    return disposition(UseDisposition::StaleState);
                }
                request.source = ingredient;
                request.tool = Some(source);
                request.station = Some(crusher.item.definition.clone());
            } else if let Some(entry) = entry {
                let retained_tool = used.filter(|tool| {
                    oteryn_gameplay_items::item_craft::carried_tool_conversion(
                        native,
                        &tool.item.definition,
                        &entry.item.definition,
                    )
                    .is_some()
                });
                if let Some(tool) = retained_tool {
                    request.source = ingredient;
                    request.tool = Some(source);
                    request.station = Some(tool.item.definition.clone());
                } else {
                    consecration_feedback = used.and_then(|used| {
                        sacred_antler_feedback(
                            native,
                            &used.item.definition,
                            &entry.item.definition,
                        )
                    });
                    request.ingredient = Some(ingredient);
                    request.station = Some(entry.item.definition.clone());
                }
            } else {
                let Some(placement) = sculpture_tile(self, actor).await else {
                    return disposition(UseDisposition::Rejected);
                };
                let (Some(index), Some(map)) = (native.item_index(), self.bundle_map()) else {
                    return disposition(UseDisposition::Rejected);
                };
                let ground = match super::super::loop_move::loop_ground_in_lane(
                    self,
                    &permit,
                    map.overlay.base(),
                    index,
                )
                .await
                {
                    Ok(ground) => ground,
                    Err(super::super::loop_move::LaneGroundError::HolderBusy(busy)) => {
                        attempt.busy = Some(busy);
                        return None;
                    }
                    Err(super::super::loop_move::LaneGroundError::Unavailable) => {
                        return disposition(UseDisposition::Rejected);
                    }
                };
                let Some((pos, _)) = ground.ground_entry(&ingredient) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = map.facts.pinned();
                let facts = ground.facts(&facts);
                let tile = view::compose_tile(ground.overlay(), &facts, pos).ok()??;
                let entry = tile
                    .entries
                    .iter()
                    .find(|entry| entry.source.key() == MapEntryKey::Ground(ingredient))?;
                let MapDefinition::Item(reference) = entry.facts.definition else {
                    return None;
                };
                let definition = super::super::item_look::typed_definition(index, reference)?;
                let tool = inventory
                    .backpack
                    .iter()
                    .flat_map(|b| &b.entries)
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .find(|entry| entry.item.item_instance_id == source)?;
                if !item_id(&tool.item.definition.production_key)
                    .zip(item_id(&definition.production_key))
                    .is_some_and(|(tool, target)| {
                        oteryn_gameplay_items::fishing::is_sculpture(tool, target)
                    })
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let actor_cell = crate::durability::spell_items_abi::decode_ground_cell(
                    &placement.spatial_position,
                )
                .ok()?;
                if actor_cell.z != i32::from(pos.floor)
                    || actor_cell.x.abs_diff(i32::from(pos.x)) > 1
                    || actor_cell.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                if entry.facts.bound
                    || facts.house_tile(pos)
                    || entry.facts.count != 1
                    || entry.facts.sub_type != 0
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                sculpture_ground = Some(GroundSculpture {
                    actor: placement,
                    target: Some(SculptureGroundTarget {
                        position: ground.pickup_cell(&ingredient)?,
                        ordinal: ground.ground_ordinal(&ingredient)?,
                    }),
                });
                request.ingredient = Some(ingredient);
                request.station = Some(definition);
            }
        }
        let (station, map_target) = {
            if let Some(station) = request.station.clone() {
                (Some(station), None)
            } else {
                let mut runtime = self.runtime.lock().await;
                let (Some(index), Some(at)) = (
                    pinned_index(&runtime, self.active_generation),
                    super::super::bundle_map_position(&mut runtime, self.movement_cells(), actor),
                ) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = at.map.facts.pinned();
                let map = super::super::world_map::MapViewSource {
                    overlay: &at.map.overlay,
                    facts: &facts,
                    content_generation: at.content_generation,
                    reset_epoch: self.reset_epoch,
                };
                let resolved = match &intent.use_with_map_item {
                    Some(MapUseTarget::Object(object)) => {
                        super::super::world_map::resolve_map_target(&map, object, |_| None::<()>)
                            .ok()
                            .map(|t| (t.pos, MapEntryKey::Base(t.placement_key)))
                    }
                    Some(MapUseTarget::Item(_)) => target
                        .and_then(|key| super::super::world_map::resolve_map_handle(&map, key).ok())
                        .and_then(|t| match t {
                            super::super::world_map::MapHandleTarget::Base {
                                pos,
                                placement_key,
                                ..
                            } => Some((pos, MapEntryKey::Base(placement_key))),
                            _ => None,
                        }),
                    None => None,
                };
                let Some((pos, key)) = resolved else {
                    return disposition(UseDisposition::StaleState);
                };
                if i16::from(pos.floor) != at.at.floor
                    || at.at.x.abs_diff(i32::from(pos.x)) > 1
                    || at.at.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                let Ok(Some(tile)) = view::compose_tile(&at.map.overlay, &facts, pos) else {
                    return disposition(UseDisposition::Rejected);
                };
                let Some(entry) = tile.entries.iter().find(|e| e.source.key() == key) else {
                    return disposition(UseDisposition::Rejected);
                };
                let site = oteryn_gameplay_world_change::fishing::site_for_appearance(
                    entry.facts.appearance_id,
                )
                .filter(|site| {
                    entry.facts.appearance_id == site.water
                        || matches!(entry.facts.definition, MapDefinition::Terrain(_))
                        || matches!(key, MapEntryKey::Base(key) if site.admits_placement(key))
                });
                if let Some(site) = site
                    && (entry.facts.appearance_id != site.water
                        || at.map.overlay.base().layer_epoch() != Some(self.reset_epoch)
                        || !at
                            .map
                            .overlay
                            .base()
                            .active_layers()
                            .iter()
                            .any(|layer| site.admits_layer(layer))
                        || !matches!(key, MapEntryKey::Base(key) if site.admits_placement(key)))
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let map_target = (
                    key,
                    facts.object_revision(match key {
                        MapEntryKey::Base(k) => k,
                        _ => return disposition(UseDisposition::Rejected),
                    }),
                    entry.facts.bound
                        || facts.house_tile(pos)
                        || entry.facts.count != 1
                        || entry.facts.sub_type != 0,
                    pos,
                    site,
                );
                let definition = match entry.facts.definition {
                    MapDefinition::Item(reference) => {
                        let Some(definition) =
                            super::super::item_look::typed_definition(index, reference)
                        else {
                            return disposition(UseDisposition::Rejected);
                        };
                        Some(definition)
                    }
                    MapDefinition::Terrain(_) if entry.facts.appearance_id == 13989 => {
                        Some(TypedDefinitionRef {
                            family: "Terrain".into(),
                            production_key: "oteryn:item.tibia.i13989".into(),
                            revision_ref: "definition-r1".into(),
                        })
                    }
                    MapDefinition::Terrain(_)
                        if entry.facts.appearance_id
                            == oteryn_gameplay_world_change::phase::BOG =>
                    {
                        Some(TypedDefinitionRef {
                            family: "Terrain".into(),
                            production_key: "oteryn:item.tibia.i12721".into(),
                            revision_ref: "definition-r1".into(),
                        })
                    }
                    _ if site.is_some() => None,
                    _ => return disposition(UseDisposition::NothingToUse),
                };
                (definition, Some(map_target))
            }
        };
        request.station = station;
        let fishing_site = map_target.and_then(|(_, _, _, _, site)| site);
        use oteryn_gameplay_world_change::contribution::{CORPSE, LakeState};
        let in_lake = map_target.is_some_and(|(_, _, invalid, pos, _)| {
            !invalid && LakeState::contains(pos.x, pos.y, pos.floor)
        });
        let lake_target = request
            .station
            .as_ref()
            .and_then(|s| item_id(&s.production_key));
        let dirty_water = lake_target.is_some_and(|id| (12558..=12563).contains(&id));
        let spent_water = lake_target.is_some_and(|id| (12558..=12560).contains(&id));
        let mut deposit = false;
        use oteryn_gameplay_items::fishing::{self, WaterFishing};
        let mut water_fishing = None;
        // Fishing is the same durable consume/mint owner as cooking, but keeps the rod and
        // consumes a worm only after the skill-scaled catch succeeds.
        if let Some((MapEntryKey::Base(key), revision, invalid, target_pos, site)) = map_target
            && (site.is_some()
                || dirty_water
                || request
                    .station
                    .as_ref()
                    .is_some_and(|s| oteryn_gameplay_items::fishing::is_water(&s.production_key)))
        {
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let entries = inventory
                .backpack
                .iter()
                .flat_map(|b| &b.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            deposit = in_lake
                && (dirty_water || lake_target == Some(LakeState::Clean.water()))
                && entries.clone().any(|entry| {
                    entry.item.item_instance_id == source
                        && entry.item.definition.production_key == CORPSE
                });
            if !deposit {
                if invalid || (in_lake && lake_target == Some(LakeState::Clean.water())) {
                    return disposition(UseDisposition::NothingToUse);
                }
                let Some(rod) = entries
                    .clone()
                    .find(|entry| entry.item.item_instance_id == source)
                    .and_then(|entry| item_id(&entry.item.definition.production_key))
                else {
                    return disposition(UseDisposition::NothingToUse);
                };
                // A plain rod still draws the baitless table from stinking spent water.
                let baitless = site.is_none() && rod == 3483 && lake_target == Some(12560);
                if spent_water && !baitless {
                    return disposition(UseDisposition::NothingToUse);
                }
                let target_id = site.map(|site| site.water).or(lake_target)?;
                let projected_desert = if matches!(
                    target_id,
                    fishing::DESERT_FISHING_WATER | fishing::DESERT_FISHING_SPENT
                ) {
                    let pos = (target_pos.x, target_pos.y, target_pos.floor.checked_neg()?);
                    let day = self
                        .root
                        .world_changes(self.world_id, self.reset_epoch)
                        .await
                        .ok()?;
                    if self.reset_epoch != 0 && day.is_none() {
                        return disposition(UseDisposition::NothingToUse);
                    }
                    day.is_some_and(|day| {
                        day.recipes.owns_tile_entry(
                            "river_runs_deep",
                            pos,
                            fishing::DESERT_FISHING_WATER,
                        )
                    })
                } else {
                    false
                };
                let mode = if site.is_some() && rod == 3483 {
                    Some(WaterFishing::Ordinary)
                } else if site.is_some() || (dirty_water && !in_lake && rod != 9306 && !baitless) {
                    None
                } else {
                    WaterFishing::classify(
                        rod,
                        target_id,
                        projected_desert,
                        fishing::is_yalahar_sewer_water(
                            target_id,
                            target_pos.x,
                            target_pos.y,
                            target_pos.floor,
                        ),
                    )
                };
                let Some(mode) = mode.filter(|mode| *mode != WaterFishing::Spent) else {
                    return disposition(UseDisposition::NothingToUse);
                };
                if (site.is_some() || mode != WaterFishing::Ordinary)
                    && self.bundle_map().is_none_or(|map| {
                        map.facts.terrain_tool_action(key) != Some(None)
                            || !map.facts.quest_callback_capacity(key, revision, 0)
                    })
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let fish_refusal = |reason| {
                    Some(UseOutcome {
                        disposition: UseDisposition::NothingToUse,
                        refusal_detail: Some(reason),
                        ..UseOutcome::rejected()
                    })
                };
                if mode == WaterFishing::DirtyLoot {
                    // No bait, skill roll or training: the rod stays the source.
                    let runtime = self.runtime.lock().await;
                    let states = self.states.spell_states.lock().await;
                    if !self
                        .states
                        .player_trades
                        .physical(command.game_session_id, Some(source))
                        || runtime.owner_fence().is_err()
                        || runtime.binding().runtime_scope() != fence.runtime_scope
                        || runtime.binding().scope_generation() != fence.scope_ownership_generation
                        || !runtime
                            .player_control_facts(actor, command.game_session_id)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                        || states.is_dead(actor)
                        || !states.spell_idle(&runtime, actor, command.game_session_id)
                    {
                        return disposition(UseDisposition::Rejected);
                    }
                    water_fishing = Some(mode);
                } else {
                    let bait = mode.bait();
                    let Some(consumable) = entries
                        .clone()
                        .find(|entry| entry.item.definition.production_key == bait)
                        .map(|entry| entry.item.item_instance_id)
                    else {
                        return fish_refusal(RefusalDetail::FishingMissingBait);
                    };
                    if !self
                        .states
                        .player_trades
                        .physical_items(command.game_session_id, [Some(source), Some(consumable)])
                    {
                        return disposition(UseDisposition::Rejected);
                    }
                    let now = self.owner_now().get();
                    let skill = {
                        let runtime = self.runtime.lock().await;
                        let states = self.states.spell_states.lock().await;
                        if runtime.owner_fence().is_err()
                            || runtime.binding().runtime_scope() != fence.runtime_scope
                            || runtime.binding().scope_generation()
                                != fence.scope_ownership_generation
                            || !runtime
                                .player_control_facts(actor, command.game_session_id)
                                .is_ok_and(|facts| facts.control_loss.is_none())
                            || states.is_dead(actor)
                            || !states.spell_idle(&runtime, actor, command.game_session_id)
                        {
                            return disposition(UseDisposition::Rejected);
                        }
                        states
                            .get(&runtime, actor, command.game_session_id)
                            .and_then(|state| state.live_skill(SkillFamily::Fishing.index(), now))
                            .and_then(|value| u16::try_from(value).ok())
                            .unwrap_or(10)
                    };
                    let rolls = fishing_rolls(
                        native.source_digest(),
                        command.game_session_id,
                        command.command_id,
                        &request.intent,
                    )?;
                    let caught = fishing::catches(skill, rolls.catch);
                    if mode == WaterFishing::MechanicalSewer {
                        let map = self.bundle_map()?;
                        if map.facts.pinned().object_revision(key) != revision {
                            return disposition(UseDisposition::StaleState);
                        }
                        use oteryn_gameplay_items::fishing::{
                            MechanicalSewerAttempt, mechanical_sewer_attempt,
                        };
                        let shock_roll = gathering_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                        .div_ceil(1000);
                        if !caught
                            && mechanical_sewer_attempt(target_id, true, true, false, shock_roll)
                                == MechanicalSewerAttempt::Shocked
                        {
                            let runtime = self.runtime.lock().await;
                            let mut states = self.states.spell_states.lock().await;
                            if runtime.owner_fence().is_err()
                                || runtime.binding().runtime_scope() != fence.runtime_scope
                                || runtime.binding().scope_generation()
                                    != fence.scope_ownership_generation
                                || !runtime
                                    .player_control_facts(actor, command.game_session_id)
                                    .is_ok_and(|facts| facts.control_loss.is_none())
                                || states.is_dead(actor)
                                || !states.spell_idle(&runtime, actor, command.game_session_id)
                                || !runtime
                                    .bound_attacker_lease(actor, command.game_session_id)
                                    .is_ok_and(|lease| {
                                        lease.character_id().as_bytes()
                                            == fence.character_id.as_bytes()
                                            && lease.generation()
                                                == fence.character_lease_generation
                                    })
                            {
                                return disposition(UseDisposition::Rejected);
                            }
                            states.apply_mechanical_fishing_shock(
                                &runtime,
                                actor,
                                command.game_session_id,
                                self.owner_now().get(),
                            )?;
                            map.facts.emit_movement_effect(target_pos, 2); // Lose energy
                            map.facts.emit_movement_effect(target_pos, 12); // Energy hit
                            self.states.chat.publish_quest_speech(
                                &runtime,
                                actor,
                                command.game_session_id,
                                "Yikes! That DID hurt!",
                            );
                        } else {
                            map.facts.emit_movement_effect(target_pos, 2); // Lose energy
                        }
                    }
                    attempt.fishing_try = Some(Arc::new(FishingTry {
                        at: now,
                        credited: AtomicBool::new(false),
                    }));
                    if !caught {
                        return fish_refusal(RefusalDetail::FishingNoCatch);
                    }
                    request.tool = Some(source);
                    request.source = consumable;
                    water_fishing = Some(mode);
                    #[cfg(test)]
                    if let Ok(barrier) = FISHING_CHECKOUT_BARRIER.try_with(std::sync::Arc::clone) {
                        barrier.0.notify_one();
                        barrier.1.notified().await;
                    }
                }
            }
        }
        let inventory = match attempt.inventory(
            self.root
                .checkout_item_use_inventory(self.character, self.holder, fence)
                .await,
        ) {
            Ok(inventory) => inventory,
            Err(error) => return error.use_outcome(),
        };
        let tool = inventory
            .backpack
            .iter()
            .flat_map(|b| &b.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == source);
        let target_id = fishing_site.map(|site| site.water).or_else(|| {
            request
                .station
                .as_ref()
                .and_then(|s| item_id(&s.production_key))
        });
        let tool_id = tool.and_then(|entry| item_id(&entry.item.definition.production_key));
        if let Some((MapEntryKey::Base(key), revision, invalid, position, _)) = map_target
            && let (Some(tool), Some(tool_id), Some(target_id)) = (tool, tool_id, target_id)
            && let Some(attempt) = deposit
                .then_some(oteryn_gameplay_items::fishing::GatheringAttempt {
                    after: None,
                    yield_item: None,
                    consumes_bait: true,
                })
                .or_else(|| thornfire::attempt(position, tool_id, target_id))
                .or_else(|| {
                    oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id)
                })
                .or_else(|| {
                    let yield_roll = if water_fishing == Some(WaterFishing::DirtyLoot) {
                        dirty_loot_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                    } else {
                        gathering_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?
                    };
                    if let Some(site) = fishing_site {
                        Some(oteryn_gameplay_items::fishing::GatheringAttempt {
                            after: Some(site.spent),
                            yield_item: site.yield_item(yield_roll),
                            consumes_bait: true,
                        })
                    } else {
                        match water_fishing {
                            Some(mode) => mode.catch(target_id, yield_roll),
                            None if matches!(tool_id, 3483 | 9306) => None,
                            None => {
                                fishing::gathering_attempt(tool_id, target_id, 10, 1, yield_roll)
                            }
                        }
                    }
                })
        {
            let seed_attempt =
                oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id);
            if invalid {
                return disposition(UseDisposition::NothingToUse);
            }
            let map = self.bundle_map()?;
            if map.facts.terrain_tool_action(key) != Some(None)
                || !map.facts.quest_callback_capacity(key, revision, 0)
            {
                return disposition(UseDisposition::NothingToUse);
            }
            if seed_attempt.is_some() {
                let after = attempt.after?;
                let appearances = std::iter::once(u32::from(after)).chain(
                    oteryn_gameplay_items::event_planting::planting_decays(after)
                        .into_iter()
                        .map(|(state, _)| state),
                );
                for appearance in appearances {
                    let appearance = u16::try_from(appearance).ok()?;
                    if map
                        .facts
                        .quest_callback_replacement(key, appearance)
                        .is_none()
                    {
                        return disposition(UseDisposition::NotPossible);
                    }
                }
            }
            let fishing_credit = if let Some(site) = fishing_site {
                if map
                    .facts
                    .quest_callback_replacement(key, site.spent)
                    .is_none()
                    || map
                        .facts
                        .quest_callback_replacement(key, site.water)
                        .is_none()
                {
                    return disposition(UseDisposition::NotPossible);
                }
                if attempt.yield_item.is_some() {
                    let catalogue = self.quest_catalogue.as_ref()?;
                    Some(
                        crate::durability::item_craft::FishingQuestCredit::from_catalogue(
                            site, catalogue,
                        )?,
                    )
                } else {
                    None
                }
            } else {
                None
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            request.gathering = Some(crate::durability::item_craft::GatheringCraft {
                scope: crate::durability::terrain_tool::TerrainScope {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_generation: native.source_digest(),
                    reset_epoch: i64::try_from(self.reset_epoch).ok()?,
                },
                mutation: crate::durability::terrain_tool::TerrainMutation {
                    quest_catalogue: None,
                    tool: source,
                    tool_key: tool.item.definition.production_key.clone(),
                    tool_revision: tool.item.definition.revision_ref.clone(),
                    placement,
                    expected_revision: i64::try_from(revision).ok()?,
                    before: u32::from(target_id),
                    after: attempt.after.map_or(0, u32::from),
                    // Crystal items.xml:18875-18881: only spent hole 7237 decays;
                    // the open 7236 made by a pick has no duration/decayTo.
                    decay: if let Some(site) = fishing_site {
                        vec![(u32::from(site.water), site.decay_ms)]
                    } else if let Some(mode) = water_fishing {
                        mode.decay(target_id)
                    } else if seed_attempt.is_some() {
                        oteryn_gameplay_items::event_planting::planting_decays(attempt.after?)
                    } else {
                        Vec::new()
                    },
                },
                attempt,
                fishing_credit,
            });
        }
        let terrain_marble_yield = request
            .gathering
            .as_ref()
            .is_some_and(|g| g.mutation.before == 10426 && g.attempt.yield_item.is_some());
        let carried_marble_yield = sculpture_ground.is_none()
            && request.ingredient.is_some()
            && target_id == Some(10426)
            && tool_id.is_some_and(|tool| {
                gathering_roll(
                    native.source_digest(),
                    command.game_session_id,
                    command.command_id,
                    &request.intent,
                )
                .and_then(|roll| {
                    oteryn_gameplay_items::fishing::gathering_attempt(tool, 10426, 10, 1, roll)
                })
                .is_some_and(|attempt| attempt.yield_item.is_some())
            });
        if terrain_marble_yield || carried_marble_yield {
            let placement = sculpture_tile(self, actor).await;
            if terrain_marble_yield && placement.is_none() {
                return None;
            }
            sculpture_ground = placement.map(|actor| GroundSculpture {
                actor,
                target: None,
            });
        }
        if !self.states.player_trades.physical_items(
            command.game_session_id,
            [
                Some(source),
                request.ingredient,
                request.tool,
                Some(request.source),
            ],
        ) {
            return disposition(UseDisposition::Rejected);
        }
        // Invalidate even when the write's reply is lost or the task is
        // cancelled. The next projection waits for the physical owner.
        let ground_change = sculpture_ground
            .as_ref()
            .map(|_| self.states.loop_ground.sculpture_change());
        let fishing_credit = request
            .gathering
            .as_ref()
            .is_some_and(|g| g.fishing_credit.is_some());
        let mut revision = if fishing_credit {
            Some(self.revision_sequencer.acquire(fence.character_id).await)
        } else {
            None
        };
        if let Some(attempt) = &attempt.fishing_try
            && !self.bind_use_receipt_owner(
                command,
                Some(super::super::session_ingress::UseReceipt::Fishing(
                    Arc::clone(attempt),
                )),
            )
        {
            return disposition(UseDisposition::Rejected);
        }
        let write = retry_busy(&retry, async || {
            if let Some(ground) = sculpture_ground.clone() {
                self.root
                    .craft_item_on_ground(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        ground,
                    )
                    .await
            } else {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        false,
                    )
                    .await
            }
        });
        #[cfg(test)]
        let write = test_event_craft_writer(write);
        let result = write.await;
        if let Some(slot) = &mut revision {
            slot.observe_endgame_progression();
            if result.is_err() {
                self.schedule_quest_refresh(command.game_session_id);
            }
        }
        drop(revision);
        if let Err(error) = &result
            && super::super::checkout_outcome(error).is_some()
        {
            attempt.busy = error.holder_busy().or(attempt.busy);
            return None;
        }
        let result = write_disposition(result).ok()?;
        drop(ground_change);
        if result == UseDisposition::Committed
            && request
                .gathering
                .as_ref()
                .is_some_and(|g| g.mutation.tool_key == "oteryn:item.tibia.i12722")
        {
            // The craft is committed; a failed wolf projection must not drop its reply.
            let _ = self
                .project_thornfire_release(command, request.command, &request.intent, &permit)
                .await;
        }
        drop(permit);
        if result == UseDisposition::Committed {
            if let Some((line, effect)) = consecration_feedback {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, line);
                let runtime = self.runtime.lock().await;
                if let Some(map) = self.bundle_map()
                    && runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok()
                    && let Ok(position) = runtime.read_actor_position(actor)
                    && let Some(tile) = super::super::quest_callbacks::native(position.position())
                {
                    map.facts.emit_movement_effect(tile, effect);
                }
            }
            self.refresh_terrain_tools().await;
            if fishing_credit {
                self.refresh_quest_session(command.game_session_id, false)
                    .await;
            }
        }
        disposition(result)
    }
}
