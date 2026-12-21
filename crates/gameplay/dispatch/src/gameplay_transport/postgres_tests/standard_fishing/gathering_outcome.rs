{
        let (next, result, actual) = if nested || dropped || setup == SculptureSetup::Offered {
            use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
            if setup == SculptureSetup::Offered {
                let binding = owner.runtime.lock().await.binding();
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(
                        binding,
                        session,
                        crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                        id(72),
                    )
                    .ok_or("offered trade fixture")?;
            }
            intent.target = UseTarget::Item(
                std::num::NonZeroU64::new(counter + source_handle).ok_or("source handle")?,
            );
            let actual = encode_item_use_intent(&intent).map_err(debug)?;
            let craft = owner.use_craft(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                intent.clone(),
                Some(ItemKey::Instance(id(71))),
                Some(ItemKey::Instance(id(72))),
            );
            let result = if let Some((peer, peer_fence)) = observer {
                use crate::gameplay_transport::container_view::ContainerObservation;
                let field = ItemKey::BrowseField {
                    x: i32::from(target_pos.x),
                    y: i32::from(target_pos.y),
                    floor: -i16::from(target_pos.floor),
                };
                let first = owner.observe_container(peer, Some(peer_fence), field).await;
                let Some(ContainerObservation::BrowseField { entries, .. }) = first else {
                    return Err("second session could not browse dropped ice".into());
                };
                assert!(
                    entries
                        .iter()
                        .any(|entry| entry.key == ItemKey::Instance(id(72)))
                );
                assert!(
                    crate::durability::item_craft::lose_item_craft_ack(craft)
                        .await
                        .is_none()
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?,
                    1,
                    "only the acknowledgement was lost",
                );
                owner.root.await_ready().await.map_err(debug)?;
                let observed = owner.observe_container(peer, Some(peer_fence), field).await;
                let Some(ContainerObservation::BrowseField { entries, .. }) = observed else {
                    return Err("second session could not browse after lost acknowledgement".into());
                };
                assert!(
                    !entries
                        .iter()
                        .any(|entry| entry.key == ItemKey::Instance(id(72)))
                );
                assert!(entries.iter().any(|entry| entry.appearance_id == 7442));
                let (_, replay, _) = exchange(&owner, admitted, command_id, &actual, None).await?;
                assert_eq!(replay, UseDisposition::Committed);
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            } else {
                craft.await
            }
            .ok_or("sculpture dispatch returned no outcome");
            if setup == SculptureSetup::Offered {
                assert_eq!(result?.disposition, UseDisposition::Rejected);
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?,
                    0
                );
                assert!(!owner.states.player_trades.open(session));
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            (admitted, result?.disposition, actual)
        } else if carried {
            super::item_craft_fixtures::exchange_carried(
                &owner,
                admitted,
                command_id,
                &payload,
                reference(rod),
                reference(water),
            )
            .await?
        } else {
            exchange(&owner, admitted, command_id, &payload, reference(rod)).await?
        };
        if let Some((health, cursor)) = before_shock {
            use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
            let map = owner.bundle_map().ok_or("sewer map")?;
            let read_player = async || -> TestResult<_> {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let player = states
                    .get(&runtime, deps.actor, session)
                    .ok_or("shock player")?;
                let now = owner.owner_now().get();
                let conditions = player.owned_conditions();
                let Some(TemporaryDisplayedAppearance::Outfit(selection)) =
                    conditions.displayed_temporary_appearance_at(now)
                else {
                    return Err("sewer shock outfit".into());
                };
                assert_eq!(
                    conditions.displayed_temporary_appearance_at(now + 3_999_999),
                    Some(TemporaryDisplayedAppearance::Outfit(selection)),
                );
                assert_eq!(
                    conditions.displayed_temporary_appearance_at(now + 4_000_000),
                    None
                );
                Ok((player.vitals().health, selection.clone()))
            };
            let after_shock = read_player().await?;
            assert_eq!(after_shock.0, health - 35);
            assert_eq!(
                after_shock.1.outfit_key,
                "oteryn:outfit.source.canary.look33"
            );
            let effects = map.facts.movement_effects_since(cursor);
            assert_eq!(
                effects
                    .iter()
                    .map(|&(_, pos, effect)| (pos, effect))
                    .collect::<Vec<_>>(),
                [(target_pos, 2), (target_pos, 12)],
            );
            let (_, replay, _) = exchange(&owner, next, command_id, &actual, None).await?;
            assert_eq!(result, UseDisposition::NothingToUse);
            assert_eq!(replay, result);
            assert_eq!(read_player().await?, after_shock);
            assert_eq!(map.facts.movement_effects_since(cursor), effects);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                0,
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_item_instances WHERE definition_production_key IN ('oteryn:item.tibia.i9307', 'oteryn:item.tibia.i3578')"
                ).fetch_one(&harness.pool).await?,
                0,
            );
        }
        drop(shock_clock);
        if deposit {
            assert_eq!(result, UseDisposition::Committed);
            assert_deposit(&harness).await?;
            let (_, replay, _) = exchange(&owner, next, command_id, &actual, None).await?;
            assert_eq!(replay, UseDisposition::Committed);
            assert_deposit(&harness).await?;
            assert_next_save(&harness, deps.admitted.world_id).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let actual_intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
            &[4, 6, 11, 15, 18],
            &actual,
        )
        .map_err(debug)?;
        assert_eq!(
            actual_intent.target,
            UseTarget::Item(
                std::num::NonZeroU64::new(counter + source_handle).ok_or("issued source handle")?
            )
        );
        if carried {
            assert_eq!(actual_intent.use_with_map_item, intent.use_with_map_item);
        }
        assert_eq!(
            result,
            if committed {
                UseDisposition::Committed
            } else {
                UseDisposition::NothingToUse
            }
        );
        let state: Option<i64> =
            sqlx::query_scalar("SELECT state_item_id FROM game_terrain_tool_transforms")
                .fetch_optional(&harness.pool)
                .await?;
        assert_eq!(
            state,
            (committed && !item_target).then(|| after.map_or(0, i64::from))
        );
        let map = owner.bundle_map().ok_or("bundle map")?;
        let tile = crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
            .map_err(debug)?
            .ok_or("target tile")?;
        if let Some(appearance) = if item_target { Some(target_id) } else { after } {
            assert!(
                tile.entries
                    .iter()
                    .any(|e| e.facts.appearance_id == appearance)
            );
        } else {
            assert!(!tile.entries.iter().any(|e| {
                e.source.key()
                    == crate::map::view::MapEntryKey::Base(
                        crate::map::view::placement_key(target_pos, u8::from(!desert_terrain))
                            .unwrap_or(0),
                    )
            }));
        }
        let live_yield: Option<i64> = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
            .bind(format!("oteryn:item.tibia.i{}", yield_item.unwrap_or(5878))).fetch_one(&harness.pool).await?;
        assert_eq!(live_yield, yield_item.map(|_| 1));
        if baitless_dirty_loot || setup == SculptureSetup::AuthoredDesert {
            let outputs: i64 = sqlx::query_scalar(
                "SELECT coalesce(sum(jsonb_array_length(outputs)), 0)::bigint
                 FROM game_item_craft_records",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(outputs, i64::from(yield_item.is_some()));
        }
        if yield_item == Some(12557) {
            assert_catch(&harness, tool == 3483).await?;
        }
        if carried && let Some(next_stage) = after {
            let minted: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
            ).bind(format!("oteryn:item.tibia.i{next_stage}")).fetch_one(&harness.pool).await?;
            assert_eq!(
                minted, 0,
                "a carried position has no map tile for its next ice stage"
            );
        }
        if full_nested
            || matches!(
                setup,
                SculptureSetup::ObtainBag | SculptureSetup::ConfiguredObtain
            )
        {
            let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(remaining, 0);
            let nested_outputs: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
            )
            .bind(id(73).as_slice())
            .bind(format!("oteryn:item.tibia.i{}", yield_item.ok_or("nested figurine")?))
            .fetch_one(&harness.pool).await?;
            assert_eq!(nested_outputs, 1, "use the selected nested bag");
        }
        if carried && after.is_some() {
            let state: i16 = sqlx::query_scalar(
                "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(72).as_slice())
            .fetch_one(&harness.pool).await?;
            assert_eq!(state, 2, "the carried ice stage is consumed");
        }
        if fallback {
            let ground_outputs: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND g.spatial_position=$2")
                .bind(format!("oteryn:item.tibia.i{}", yield_item.ok_or("fallback figurine")?))
                .bind(crate::durability::map_item_mint_audit::map_item_spatial_position(start.x, start.y, start.floor))
                .fetch_one(&harness.pool).await?;
            assert_eq!(ground_outputs, 1);
        }
        if let Some(10427..=10429) = yield_item {
            let text: Option<String> = sqlx::query_scalar("SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1")
                .bind(format!("oteryn:item.tibia.i{}", yield_item.unwrap_or_default())).fetch_optional(&harness.pool).await?;
            let sculptor: String = sqlx::query_scalar(
                "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert!(
                text.is_some_and(|text| text.contains(&sculptor)),
                "figurine has the sculptor's name"
            );
        }
        let tool_quantity: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1").bind(rod).fetch_one(&harness.pool).await?;
        assert_eq!(tool_quantity, 1);
        let bait: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
        )
        .bind(supplies.0)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            bait,
            if item_target {
                0
            } else if matches!(tool, 3483 | 9306) && committed && !baitless_dirty_loot {
                2
            } else {
                3
            }
        );
        let earned = match (tool, target_id, yield_item) {
            (5908, 5969, Some(5878)) => Some("oteryn:achievement/skin_deep"),
            (5942, 5995, Some(5906)) => Some("oteryn:achievement/ashes_to_dust"),
            (3483 | 9306, 7236, Some(7158 | 3580 | 7159)) => {
                Some("oteryn:achievement/exquisite_taste")
            }
            (3483 | 9306, 7236, Some(3578)) => Some("oteryn:achievement/here_fishy_fishy"),
            _ => None,
        };
        let achievement = super::achievement_granters::assert_gathering(&harness, earned).await?;
        if committed {
            let (_, replay, _) = exchange(&owner, next, command_id, &actual, None).await?;
            assert_eq!(replay, UseDisposition::Committed);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                1
            );
            owner.refresh_terrain_tools().await;
        }
        assert_eq!(
            achievement,
            super::achievement_granters::assert_gathering(&harness, earned).await?
        );
        if let Some((first, counted, total, granted)) = sculpture {
            let receipt: String =
                sqlx::query_scalar("SELECT event_id::text FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?;
            let first = format!("oteryn:achievement/{first}");
            let first_event: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT source_event_id FROM game_account_achievement_grant_requests WHERE achievement_key=$1 AND source_kind='oteryn:item-craft'",
            )
            .bind(&first)
            .fetch_optional(&harness.pool)
            .await?;
            assert_eq!(
                first_event.as_deref(),
                granted.then_some(receipt.as_bytes()),
                "{first}"
            );
            let facts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(&first)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(facts, i64::from(granted), "{first}");
            let progress = super::achievement_granters::assert_progress(
                &harness,
                &format!("oteryn:achievement/{counted}"),
                total - i64::from(!granted),
                granted,
                "oteryn:item-craft",
            )
            .await?;
            assert_eq!(
                progress.as_ref().map(|(_, event, _)| event.as_slice()),
                granted.then_some(receipt.as_bytes())
            );
        }
        if let Some(candidate) = &mut stale_pickup {
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("pickup lane")?;
            let outcome = owner
                .root
                .commit_map_item_mint(&permit, owner.character, owner.holder, fence, candidate)
                .await;
            assert!(
                matches!(
                    outcome,
                    Err(crate::durability::map_item_mint::MapItemMintError::Refused(
                        crate::durability::map_item_mint::MapItemMintRefusal::AlreadyTaken
                    ))
                ),
                "stale pickup: {outcome:?}"
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_map_item_mint_receipts")
                    .fetch_one(&harness.pool)
                    .await?,
                0
            );
            if after == Some(7442) {
                let mut request = candidate.request().clone();
                request.command = crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(1000).map_err(debug)?,
                );
                let definition = crate::gameplay_transport::item_look::typed_definition(
                    index,
                    reference("oteryn:item.tibia.i7442").ok_or("sculpture ref")?,
                )
                .ok_or("sculpture definition")?;
                request.item =
                    crate::gameplay_transport::item_ref_admission::generation_item_facts(
                        native,
                        &definition,
                    )
                    .map_err(debug)?;
                let mut fresh = owner
                    .root
                    .freeze_map_item_mint(owner.character, owner.holder, fence, request)
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    owner
                        .root
                        .commit_map_item_mint(
                            &permit,
                            owner.character,
                            owner.holder,
                            fence,
                            &mut fresh
                        )
                        .await
                        .map_err(debug)?,
                    crate::durability::map_item_mint::MapItemMintOutcome::Committed(_)
                ));
                let key: String = sqlx::query_scalar(
                    "SELECT definition_production_key FROM game_map_item_mint_receipts",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(key, "oteryn:item.tibia.i7442");
            }
        }
        if (sewer || desert) && committed {
            let schedule: (Vec<i64>, Vec<i64>) = sqlx::query_as(
                "SELECT decay_states,decay_delays FROM game_terrain_tool_transforms",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(schedule, (vec![i64::from(target_id)], vec![1_200_000]));
            // Receipt replay preserves the rod and consumes exactly one unit of bait.
            let bait: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
            )
            .bind(bait_key)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(bait, 2);
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool)
                .await?;
            owner.refresh_terrain_tools().await;
            let map = owner.bundle_map().ok_or("bundle map")?;
            let tile =
                crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
                    .map_err(debug)?
                    .ok_or("tile")?;
            assert!(
                tile.entries
                    .iter()
                    .any(|e| e.facts.appearance_id == target_id)
            );
        }
        if target_id == 7236 && committed {
            let schedule: (Vec<i64>, Vec<i64>) = sqlx::query_as(
                "SELECT decay_states,decay_delays FROM game_terrain_tool_transforms",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(schedule, (vec![7200], vec![900_000])); // Crystal items.xml:18879-18880.
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool)
                .await?;
            owner.refresh_terrain_tools().await;
            let map = owner.bundle_map().ok_or("bundle map")?;
            let tile =
                crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
                    .map_err(debug)?
                    .ok_or("tile")?;
            assert!(tile.entries.iter().any(|e| e.facts.appearance_id == 7200));
        }
        if matches!(setup, SculptureSetup::ShimmerCoolingDown | SculptureSetup::ShimmerCooldownExpired) {
            use crate::durability::item_craft::{GatheringCraft, ItemCraftRequest, gathering_roll};
            use crate::durability::terrain_tool::{TerrainMutation, TerrainScope};
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
            use oteryn_gameplay_items::fishing::WaterFishing;

            // Recover the same tile while retaining the Character's cooldown.
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool).await?;
            owner.refresh_terrain_tools().await;
            let (placement, map_revision, revision, state): (Vec<u8>, String, i64, i64) =
                sqlx::query_as("SELECT placement,map_revision,object_revision,state_item_id FROM game_terrain_tool_transforms")
                    .fetch_one(&harness.pool).await?;
            assert_eq!(state, i64::from(target_id));
            let expired = setup == SculptureSetup::ShimmerCooldownExpired;
            if expired {
                sqlx::query("UPDATE game_fishing_shimmer_cooldowns SET available_at=clock_timestamp()-interval '1 second'")
                    .execute(&harness.pool).await?;
            }
            let prior: String = sqlx::query_scalar("SELECT available_at::text FROM game_fishing_shimmer_cooldowns")
                .fetch_one(&harness.pool).await?;
            let (command, catch) = (command_id + 1..command_id + 10_001).find_map(|command| {
                let roll = gathering_roll(native.source_digest(), session, command, &actual)?;
                let catch = WaterFishing::Dirty.catch(target_id, roll)?;
                (catch.yield_item == Some(12557)).then_some((command, catch))
            }).ok_or("second rare catch roll")?;
            let request = ItemCraftRequest {
                command: CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                source: id(72),
                tool: Some(id(71)),
                ingredient: None,
                station: None,
                intent: actual,
                gathering: Some(GatheringCraft {
                    scope: TerrainScope { map_revision, content_generation: native.source_digest(), reset_epoch: i64::try_from(epoch)? },
                    mutation: TerrainMutation {
                        quest_catalogue: None,
                        tool: id(71),
                        tool_key: rod.into(),
                        tool_revision: "definition-r1".into(),
                        placement,
                        expected_revision: revision,
                        before: target_id.into(),
                        after: (target_id - 3).into(),
                        decay: WaterFishing::Dirty.decay(target_id),
                    },
                    attempt: catch,
                    fishing_credit: None,
                }),
                enchanting: None,
            };
            let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(
                fence.runtime_scope,
            ).await.map_err(debug)?;
            let weights = NativeItemWeights(native);
            let writer = || harness.root.craft_item(&permit, &authority, &harness.node, fence, request.clone(), native, &weights, false);
            assert_eq!(writer().await?, Some(UseDisposition::Committed));
            assert_eq!(writer().await?, Some(UseDisposition::Committed));
            let (output, receipts): (String, i64) = sqlx::query_as(
                "SELECT max(outputs->0->>'key'),count(*) FROM game_item_craft_records WHERE command_id=$1::text::numeric",
            ).bind(command.to_string()).fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 1);
            assert_eq!(output, if expired { "oteryn:item.tibia.i12557" } else { "oteryn:item.tibia.i3111" });
            let unchanged: bool = sqlx::query_scalar(
                "SELECT available_at=$1::text::timestamptz FROM game_fishing_shimmer_cooldowns",
            ).bind(prior).fetch_one(&harness.pool).await?;
            assert_eq!(unchanged, !expired);
            let bait: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE definition_production_key=$1")
                .bind(bait_key).fetch_one(&harness.pool).await?;
            assert_eq!(bait, 1);
        }
        eprintln!(
            "FIXM09_PG_END tool={tool} target={target_id} duration={:?}",
            started.elapsed()
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED P11 gathering tool={tool} target={target_id} earned={earned:?}"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
}
