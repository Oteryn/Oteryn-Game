use super::*;
use crate::node::quest_log_content::load_boot_quest_catalogue;

pub(super) struct ChannelBoot<'a> {
    pub(super) root: &'a DurabilityRoot,
    pub(super) material: &'a Material,
    pub(super) part: &'a channel_set::ChannelPart<'a>,
    pub(super) proof: &'a NodeIncarnationProof,
    pub(super) assignment: &'a RuntimeScopeAssignment,
    /// The checked bundle, for the first Channel only.
    pub(super) bundle: Option<crate::map::boot::CheckedBundle>,
    /// The prepared first Channel, whose content and World the next ones share.
    pub(super) first: Option<&'a PreparedChannel>,
    pub(super) npc_boot: Option<&'a bundle_npcs::NpcBoot>,
    pub(super) reset_epoch: u64,
    pub(super) signalled: &'a CancellationToken,
}

pub(super) struct PreparedChannel {
    pub(super) soulpit_template:
        Option<crate::content::soulpit_activity::QualifiedSoulpitActivityTemplate>,
    pub(super) activity_templates:
        Vec<crate::content::bosses::activity_template::QualifiedActivityRoomTemplate>,
    pub(super) active_content: ContentActivationController,
    pub(super) qualified_room: crate::content::QualifiedNativeEntryRoom,
    pub(super) movement_cells: crate::content::NativeEntryMovementCells,
    pub(super) bundle: Option<crate::map::boot::BundleWorld>,
    pub(super) house_catalogue: Option<public_house_catalogue::HouseCatalogue>,
    pub(super) combat_room: Option<crate::content::QualifiedNativeEntryRoom>,
    pub(super) spells: crate::spell::SpellBook,
    pub(super) imported_charms: crate::content::charm_source::CanonicalCharmCatalogue,
    pub(super) _wheel_gem_data: oteryn_gameplay_progression::wheel_gem_data::WheelGemData,
    pub(super) achievements: crate::achievement_catalogue::AchievementCatalogue,
    pub(super) quest_catalogue: std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>,
    pub(super) quest_log_content: crate::gameplay_transport::quest_log::QuestLogLines,
    pub(super) door: Mutex<crate::world_runtime::LocalObjectRuntime>,
    pub(super) chest: crate::content::CanonicalReferencePlayableContent,
    pub(super) runtime: std::sync::Arc<Mutex<ChannelRuntimeV1>>,
    pub(super) required_capabilities: std::sync::Arc<
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities,
    >,
}

pub(super) async fn prepare_channel(
    boot: ChannelBoot<'_>,
) -> Result<Option<(PreparedChannel, bundle_npcs::TimedNpcSpawns)>, BootError> {
    let ChannelBoot {
        root,
        material,
        part,
        proof,
        assignment,
        bundle,
        first,
        npc_boot,
        reset_epoch,
        signalled,
    } = boot;
    let config = part.config;
    let scope = RuntimeScopeRefV1::channel(material.world, part.channel);
    let generation = assignment.ownership_generation;
    let fact = proof.fact();
    boot_report::start(Step::Activation);
    let (active_content, content) = boot_report::complete(
        Step::Activation,
        match first {
            Some(first) => {
                activate_further_content(root, material.world, part.channel, first).await
            }
            None => activate_content(root, material.world, part.channel, reset_epoch).await,
        },
    )?;
    let qualified_room = content.qualified_room().clone();

    let (channel_pin, movement_cells, door_content, spawn_source) = content.into_channel_parts();
    // Spell cast §3 (SPELL-D1): the V1 spell book is loaded with the Content activation, before
    // the Channel runtime; a book that does not load refuses readiness.
    let gameplay = active_content
        .active()
        .ok_or(BootError::ContentActivation("active generation"))?
        .native_gameplay();
    // MAP-CUTOVER-1b: a bundle World's Channel moves over the bundle from its configured start,
    // carries its map view in the movement cells and has no entry room: no door, chest, spell
    // or field qualification of the fixture room applies to it (§1.2).
    // SP02 projects the committed reset day's physical map before any map owner is built.
    boot_report::start(Step::WorldChanges);
    let mut daily = match root
        .world_changes(material.world, reset_epoch)
        .await
        .map_err(|_| BootError::ContentActivation("durable world changes"))?
    {
        Some(day) => day,
        None if reset_epoch == 0 => bootstrap_world_changes(),
        None => return Err(BootError::Readiness("current world-change epoch")),
    };
    let mut seasonal_rewards = oteryn_gameplay_world_change::rules::SeasonalRewards::default();
    if reset_epoch != 0 {
        root.world_change_calendar(material.world, reset_epoch)
            .await
            .map_err(|_| BootError::Readiness("world change calendar"))?;
        let (occurrence, rewards) = root
            .world_change_projection(material.world, reset_epoch)
            .await
            .map_err(|_| BootError::Readiness("world change snapshot"))?;
        daily.recipes = occurrence.recipes;
        seasonal_rewards = rewards;
        daily.lumberjack = occurrence.lumberjack;
        daily.fury_gates = occurrence.fury_gates;
        daily.grimvale_full_moon = occurrence.grimvale_full_moon;
        daily.their_masters_voice = occurrence.their_masters_voice;
        daily.lightbearer_active = occurrence.lightbearer_active;
        daily.lightbearer_reward_until_ms = occurrence.lightbearer_reward_until_ms;
    }
    // W05d: only the reset owner's immutable annual decision activates actors.
    // A later process restart cannot move the holiday or substitute a new clock.
    let mut seasonal = root
        .active_world_seasonal_events(material.world, reset_epoch)
        .await
        .map_err(|_| BootError::Readiness("seasonal calendar binding"))?;
    seasonal.extend(
        root.active_world_seasonal_occurrences(material.world, reset_epoch)
            .await
            .map_err(|_| BootError::Readiness("seasonal occurrences"))?
            .into_iter()
            .map(|event| event.key),
    );
    event(&format!(
        "event=seasonal_calendar reset_epoch={reset_epoch} active={seasonal:?}"
    ));
    boot_report::start(Step::Maps);
    let bundle = bundle
        .map(|checked| {
            let checked = daily_world_changes::bind_layers(checked, &daily, &seasonal)
                .map_err(BootError::WorldBundle)?;
            let checked =
                daily_world_changes::prepare_content_map(checked, material.world, &daily, gameplay)
                    .map_err(BootError::WorldBundle)?;
            boot_bundle_world(checked, material.world, part.channel, gameplay)
        })
        .or_else(|| {
            let first = first?.bundle.as_ref()?;
            Some(further_bundle_world(first, material.world, part.channel))
        })
        .transpose()?;
    if let Some(world) = &bundle {
        activate_floor_changes(world)?;
    }
    let (channel_pin, movement_cells) = match &bundle {
        Some(world) => (
            bundle_channel_pin(&channel_pin, world)?,
            world
                .movement_cells(&movement_cells)
                .map_err(|_| BootError::ContentActivation("world bundle movement cells"))?,
        ),
        None => (channel_pin, movement_cells),
    };
    if let Some(world) = &bundle {
        root.record_activation_bundle(proof, assignment, &channel_pin, world.map_revision())
            .await
            .map_err(|_| BootError::ContentActivation("runtime bundle binding"))?;
    }
    if let Some(world) = &bundle
        && let Some((default_town, temples)) =
            crate::node::offline_admin::TempleMap::qualified_temples(world.base())
    {
        let temples = temples
            .into_iter()
            .map(|(town, cell)| {
                (
                    town.to_string(),
                    serde_json::json!([cell.x, cell.y, cell.floor]),
                )
            })
            .collect();
        root.record_activation_temples(
            proof,
            crate::durability::content_activation::ActivationTempleCatalogue {
                world: material.world,
                channel: part.channel,
                sequence: channel_pin.activation_sequence(),
                artifact: channel_pin.server_artifact_digest(),
                map: world.map_revision_digest(),
                frame: world.frame_binding_digest(material.world),
                bundle: world.base().digest(),
                default_town,
                temples: serde_json::Value::Object(temples),
            },
        )
        .await
        .map_err(|_| BootError::ContentActivation("offline temple catalogue"))?;
    }
    boot_report::loaded(Step::Maps, 1); // One active Channel map, bundle or native entry.
    boot_report::start(Step::Houses);
    let houses = bundle.as_ref().map_or(0, |world| {
        world
            .facts()
            .house_ids()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    });
    let house_catalogue = bundle
        .as_ref()
        .map(public_house_catalogue::HouseCatalogue::build);
    boot_report::loaded(Step::Houses, houses);
    // BUNDLE-COMBAT-ENABLE-1: player auto-attack and native combat casts read the qualified
    // room; a bundle World serves them the room's bundle view, whose identities are the bundle
    // pin's. Every other `qualified_room` consumer stays closed for a bundle World (§1.2).
    let combat_room = match &bundle {
        Some(world) => bundle_combat_room(&qualified_room, world, material.world, &movement_cells),
        None => Some(qualified_room.clone()),
    };
    let soulpit_template = combat_room.as_ref().and_then(|room| {
        match active_content
            .qualify_soulpit_activity_template(room, &config.readiness.content_revision)
        {
            Ok(template) => Some(template),
            Err(reason) => {
                let detail = format!("state=unavailable reason={reason:?}");
                emit(
                    PROCESS,
                    &optional_template_refusal("soulpit_template", &detail),
                );
                None
            }
        }
    });
    let candidates = crate::content::bosses::activity_template::captured_boss_levers()
        .map_err(|_| BootError::ContentActivation("Crystal boss source capture"))?;
    let (activity_templates, activity_diagnostics) = if let Some(room) = combat_room.as_ref() {
        active_content.qualify_initial_activity_template(
            &qualified_room,
            room,
            &config.readiness.content_revision,
            &candidates,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    crate::durability::activity_handoff::ActivityHandoffOwner::new(root.clone())
        .publish_qualified_boss_rooms(proof, &activity_templates)
        .await
        .map_err(|_| BootError::ContentActivation("qualified activity catalogue publication"))?;
    report_activity_template_refusals(activity_diagnostics, emit);
    for template in &activity_templates {
        event(&format!(
            "event=activity_template state=qualified key={} revision={} source={}",
            template.template_key(),
            template.template_revision(),
            template.source_path()
        ));
    }
    // ADMIT0/D1081: validate the real scope offer before any readiness publication.
    // The generation is the operator assignment just resolved above, not config.
    // D1442 registers WORLD_SPATIAL_FIELDS=30 behind a closed offer gate; D1083 keeps
    // WORLD_INTERACTION's gate closed, so only offered floor members bind (fail closed).
    use crate::gameplay_transport::world_required_capabilities::{
        BoundRequiredCapabilities, offered_for_scope, with_cyclopedia_offer,
        with_native_map_presentation_offer,
    };
    let active = active_content.active();
    let offers = crate::gameplay_transport::with_store_offer(
        offered_for_scope(bundle.is_some(), active),
        config.platform.store.is_some(),
    );
    let offers =
        with_native_map_presentation_offer(offers, active, combat_room.as_ref(), &channel_pin);
    let required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &config.readiness.required_gameplay_capabilities,
        scope,
        generation,
        &config.readiness.world_policy_revision,
        with_cyclopedia_offer(offers, active, &movement_cells),
    )
    .map_err(|_| BootError::Readiness("required gameplay capabilities"))?;
    let spells = match gameplay {
        Some(native) => native.spell_book().clone(),
        None => crate::spell::cast::v1_spell_book()
            .map_err(|_| BootError::ContentActivation("spell book"))?,
    };
    // Data-only Charm import: retain the complete typed catalogue for this serve lifetime.
    // A malformed source refuses readiness; importing it does not qualify a generation,
    // advertise Charm commands or activate effects whose gameplay consumers are unfinished.
    let imported_charms = crate::content::charm_source::CanonicalCharmCatalogue::embedded()
        .map_err(|_| BootError::ContentActivation("charm source catalogue"))?;
    let (charm_index, charm_shard) = imported_charms.source_bytes();
    event(&format!(
        "event=charm_catalogue state=imported definitions={} source_bytes={} source_sha256={}",
        imported_charms.catalogue().definitions().count(),
        charm_index.len() + charm_shard.len(),
        hex(&imported_charms.source_digest()),
    ));
    // Data import only: retain the qualified reference catalogue for this boot. Loading
    // it does not admit Wheel stages, effects, paid Atelier operations or Item definitions.
    let _wheel_gem_data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
        .map_err(|_| BootError::ContentActivation("Wheel/Gem reference data"))?;
    event("event=wheel_gem_data state=loaded runtime_admitted=false");
    // ACHIEVEMENT: the Achievement catalogue loads with the Content activation as well; a
    // malformed catalogue, or activated Content whose RewardClaim names an achievement the
    // catalogue lacks (contract §3.3), refuses readiness. The gameplay seam takes it for the
    // `ACCOUNT_ACHIEVEMENTS_QUERY` display read and the chest USE dispatch (C2).
    let achievements = crate::achievement_catalogue::AchievementCatalogue::embedded()
        .map_err(|_| BootError::ContentActivation("achievement catalogue"))?;
    if !achievements
        .unbound_reward_claim_achievements(&door_content)
        .is_empty()
    {
        return Err(BootError::ContentActivation(
            "reward claim achievement not in the catalogue",
        ));
    }
    let (quest_catalogue, quest_log_content, quest_event) = load_boot_quest_catalogue(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state,
        &config.readiness.content_revision,
    )?;
    event(&quest_event);
    // #162 5868482467 (M2b): bind the entry room's one door `LocalObjectRuntime` once, at
    // Channel activation, from this exact activated content — never from a value a later
    // `USE_INTENT` is validating against it. `scope`/`generation` are this same activation's
    // own committed scope and ownership generation (bound above, before the Channel runtime).
    let door_scope_generation = ScopeOwnershipGeneration::new(assignment.ownership_generation)
        .map_err(|_| BootError::Readiness("native entry door scope generation"))?;
    let door_content_generation =
        crate::world_runtime::ReferenceContentGeneration::from_content(&door_content)
            .map_err(|_| BootError::Readiness("native entry door content generation"))?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_activation(
        scope,
        door_scope_generation,
        door_content_generation,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            &door_content,
            &door_fence,
            scope,
            door_scope_generation,
        )
        .map_err(|_| BootError::Readiness("native entry door runtime binding"))?,
    );
    // C2 (#162 5914960502 Q2a): inject the entry room's one reward chest, its RewardClaim and
    // the reward and backpack Item definitions into a clone of this same activated content,
    // like the door above. The compiled Content and its digests stay unchanged. Its claim's
    // achievement (none today) must be in the catalogue, as for the activated content.
    boot_report::start(Step::Items);
    let chest = match bundle {
        Some(_) => door_content.clone(),
        None => crate::interaction_chest_use::with_entry_chest(&door_content)
            .map_err(|_| BootError::ContentActivation("native entry chest content"))?,
    };
    if !achievements
        .unbound_reward_claim_achievements(&chest)
        .is_empty()
    {
        return Err(BootError::ContentActivation(
            "reward claim achievement not in the catalogue",
        ));
    }
    let items = gameplay.and_then(|native| native.item_index()).map_or_else(
        || {
            chest
                .definitions
                .iter()
                .filter(|def| matches!(def.kind, crate::content::ReferenceDefinitionKind::Item(_)))
                .count()
        },
        |index| {
            (1..=u32::MAX)
                .map_while(|reference| {
                    std::num::NonZeroU32::new(reference)
                        .and_then(|reference| index.definition_at(reference))
                })
                .count()
        },
    );
    boot_report::loaded(Step::Items, items);
    check_chest_quest_transitions(&chest, &quest_catalogue)?;
    let mut channel_runtime = ChannelRuntimeV1::from_committed_assignment(
        material.world,
        part.channel,
        fact.node_id(),
        fact.registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        usize::try_from(config.scope.preproduction_actor_capacity)
            .map_err(|_| BootError::Readiness("channel runtime capacity"))?,
        channel_pin,
    )
    .map_err(|_| BootError::Readiness("channel runtime composition"))?;
    if let Some(native) = gameplay {
        native
            .install_companion_policies(&mut channel_runtime)
            .map_err(|_| BootError::ContentActivation("active creature policies"))?;
    }
    if let Some(world) = &bundle {
        let spawns = world
            .boss_spawns()
            .into_iter()
            .map(
                |(key, creature, (x, y, floor), policy)| crate::foundation::BossSpawn {
                    key,
                    creature,
                    position: crate::foundation::MovementLocalPosition { x, y, floor },
                    policy,
                    actor: None,
                    cycle: 0,
                    pending_claim: false,
                },
            )
            .collect();
        channel_runtime
            .configure_boss_spawns(spawns)
            .map_err(|_| BootError::Readiness("boss spawn configuration"))?;
    }
    channel_runtime.install_seasonal_events(&seasonal);
    channel_runtime.install_seasonal_rewards(
        seasonal_rewards.respawn_multiplier,
        seasonal_rewards.regeneration_multiplier,
    );
    // NPC-LOAD-1: the bundle's NPC actors take their cells at Channel start, before any creature.
    boot_report::start(Step::Npcs);
    let placed_npcs = bundle_npcs::place(&mut channel_runtime, npc_boot, Some(&daily))?;
    if daily.world_counters {
        let cycles = daily
            .counter_cycles()
            .map(|(key, generation)| (key.to_owned(), generation))
            .collect();
        channel_runtime
            .install_world_change_cycles(daily.reset_epoch, cycles)
            .map_err(|_| BootError::Readiness("world change counter projection"))?;
    }
    if let Some(rule) = oteryn_gameplay_world_change::owner::contribution_rule("swamp_fever")
        && rule.suppresses_loot(daily.swamp_fever)
    {
        channel_runtime
            .install_world_loot_exclusion(&rule.drop_creature, &rule.item)
            .map_err(|_| BootError::Readiness("world change loot projection"))?;
    }
    // W05b: the server save's daily world changes, rolled once per reset epoch.
    let daily_npcs =
        daily_world_changes::apply(&mut channel_runtime, npc_boot, &daily, bundle.as_ref());
    if let Some(world) = &bundle {
        crate::node::raid_scheduler::world_changes::project_map_parts(
            world.facts(),
            world.base(),
            &daily,
        )
        .map_err(|_| BootError::Readiness("world change map projection"))?;
    }
    if let Some(world) = &bundle
        && let Some(now) = crate::world_clock::now_utc_ms()
    {
        crate::world_clock::WorldClockSource::new(
            crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
        )
        .project_light_period(world.base(), world.facts(), now)
        .map_err(|_| BootError::Readiness("light-period map projection"))?;
    }
    let daily_items = daily_world_changes::apply_items(bundle.as_ref(), &daily);
    event(&format!(
        "event=daily_world_change reset_epoch={} thawing={} their_masters_voice={} \
         oriental_trader={:?} grimvale_full_moon={} flower_month={} npcs={daily_npcs} \
         items={daily_items}",
        daily.reset_epoch,
        daily.thawing,
        daily.their_masters_voice,
        daily.oriental_trader,
        daily.grimvale_full_moon,
        daily.flower_month,
    ));
    let npc_calendar = conditional_npc_calendar(root, material.world, reset_epoch).await?;
    let mut timed_npcs = timed_npc_spawns(npc_boot, &seasonal, bundle.as_ref(), npc_calendar);
    timed_npcs
        .refresh_event_contacts(root, material.world)
        .await
        .map_err(|_| BootError::Readiness("event NPC presence"))?;
    timed_npcs.set_brutus_present(
        root.cake_brutus_present(material.world)
            .await
            .map_err(|_| BootError::Readiness("Cake Brutus projection"))?,
    );
    // W05c: the day/night NPCs of the current world minute; one that cannot stand yet is
    // retried by the world tick (`supervision.rs` `timed_npc_loop`).
    boot_report::loaded(Step::Npcs, placed_npcs + daily_npcs);
    match crate::world_clock::now_utc_ms()
        .and_then(|now| timed_npcs.tick(&mut channel_runtime, now))
    {
        Some(Ok(_)) => {}
        Some(Err(_)) | None => {
            boot_report::retry(Step::Npcs, BootErrorKind::ReadinessFailed.code());
        }
    }
    boot_report::start(Step::Spawns);
    boot_report::start(Step::Monsters);
    let (spawned_monsters, spawn_windows) = match &bundle {
        Some(world) => match realize_bundle_spawns(
            &mut channel_runtime,
            world,
            daily.thornfire_stage,
            signalled,
        )
        .await?
        {
            Some(realized) => realized,
            None => {
                stopped_before_ready();
                return Ok(None);
            }
        },
        None => {
            let source_count = usize::from(spawn_source.is_some());
            let realized = realize_fixture_spawns(&mut channel_runtime, spawn_source, false)?;
            boot_report::loaded(Step::Spawns, source_count);
            (realized, u64::from(realized > 0))
        }
    };
    boot_report::loaded(Step::Monsters, spawned_monsters);
    crate::node::raid_scheduler::world_changes::project(
        &mut channel_runtime,
        &daily,
        Default::default(),
    )
    .map_err(|_| BootError::Readiness("world change spawn projection"))?;
    boot_report::loaded(
        Step::WorldChanges,
        [
            daily.fury_gates.is_some(),
            daily.lumberjack,
            daily.thawing,
            daily.their_masters_voice,
            daily.oriental_trader.is_some(),
            daily.grimvale_full_moon,
            daily.flower_month,
            daily.stampede,
            daily.fire_from_the_earth,
            daily.world_counters,
        ]
        .into_iter()
        .filter(|active| *active)
        .count(),
    );
    event(&format!(
        "event=creature_spawns state=realized spawned_monsters={spawned_monsters} windows={spawn_windows}"
    ));
    let runtime = Mutex::new(channel_runtime);
    event(&format!(
        "event=channel_runtime state=bootstrapped ownership_generation={} source_revision={} capacity={}",
        assignment.ownership_generation,
        assignment.source_revision,
        config.scope.preproduction_actor_capacity
    ));
    Ok(Some((
        PreparedChannel {
            soulpit_template,
            activity_templates,
            active_content,
            qualified_room,
            movement_cells,
            bundle,
            house_catalogue,
            combat_room,
            spells,
            imported_charms,
            _wheel_gem_data,
            achievements,
            quest_catalogue,
            quest_log_content,
            door,
            chest,
            runtime: std::sync::Arc::new(runtime),
            required_capabilities,
        },
        timed_npcs,
    )))
}

// Epoch zero has no committed day. Never manufacture a local activation roll here.
pub(super) fn bootstrap_world_changes() -> oteryn_gameplay_world_change::daily::DailyWorldChanges {
    oteryn_gameplay_world_change::daily::DailyWorldChanges {
        recipes: Default::default(),
        reset_epoch: 0,
        encounters: 0,
        nomads: None,
        fury_gates: None,
        fury_exit: "fury_gates/abdendriel",
        nightmare_isles: "nightmare_isle/ankrahmun-north",
        spirit_grounds: None,
        thawing: false,
        their_masters_voice: false,
        oriental_trader: None,
        grimvale_full_moon: false,
        flower_month: false,
        down_the_drain: None,
        seasonal_hatch_date: None,
        stampede: false,
        noodles_anchor: None,
        dog_lady: false,
        noodles_state: None,
        lake_state: Default::default(),
        fire_from_the_earth: false,
        river_flowing: None,
        world_counters: false,
        after_ordered_boss: false,
        swamp_fever: None,
        lumberjack: false,
        thornfire_stage: 0,
        poacher_caves: false,
        counter_stages: [0; oteryn_gameplay_world_change::counter::COUNTER_COUNT],
        counter_generations: [0; oteryn_gameplay_world_change::counter::COUNTER_COUNT],
        counter_quest_occurrences: [0; oteryn_gameplay_world_change::counter::COUNTER_COUNT],
        counter_age: [0; oteryn_gameplay_world_change::counter::COUNTER_COUNT],
        counter_progress: [[0; 3]; oteryn_gameplay_world_change::counter::COUNTER_COUNT],
        shared_used_sources_mask: 0,
        lightbearer_active: false,
        lightbearer_reward_until_ms: 0,
    }
}
pub(super) fn timed_npc_spawns(
    npc_boot: Option<&bundle_npcs::NpcBoot>,
    seasonal: &[String],
    bundle: Option<&crate::map::boot::BundleWorld>,
    npc_calendar: Option<(u8, u8)>,
) -> bundle_npcs::TimedNpcSpawns {
    bundle_npcs::TimedNpcSpawns::from_boot(npc_boot)
        .with_seasonal(
            npc_boot,
            seasonal,
            |position| {
                bundle.is_some_and(|world| {
                    if bundle_npcs::is_brutus_tile(position) {
                        // Crystal data-global/scripts/lib/a_piece_of_cake_config.lua:470 force=true bypasses collision on
                        // this exact source tile. A plain captured tile needs no
                        // floor/teleport redirection; unresolved redirects refuse
                        // qualification rather than silently placing incorrectly.
                        world
                            .base()
                            .tile(position.x, position.y, position.floor)
                            .is_some()
                            && !world.floors().contains(position)
                            && world.floors().teleport(position).is_none()
                    } else {
                        world.enterable(position)
                    }
                })
            },
            bundle,
        )
        .with_calendar(npc_calendar)
}

pub(super) async fn conditional_npc_calendar(
    root: &DurabilityRoot,
    world: WorldId,
    reset_epoch: u64,
) -> Result<Option<(u8, u8)>, BootError> {
    root.active_server_save_day(world, reset_epoch)
        .await
        .map_err(|_| BootError::Readiness("conditional NPC calendar binding"))
}

#[cfg(test)]
mod worldchg_bootstrap_tests {
    #[test]
    fn worldchg_bootstrap_uninitialized_epoch_has_no_activation() {
        let day = super::bootstrap_world_changes();
        for key in [
            "thawing",
            "their_masters_voice",
            "oriental_trader",
            "grimvale",
            "stampede",
            "down_the_drain",
        ] {
            assert!(!oteryn_gameplay_world_change::owner::is_active(&day, key));
        }
    }
}

fn report_activity_template_refusals(
    diagnostics: Vec<crate::content::bosses::activity_template::ActivityTemplateDiagnostic>,
    emit: fn(&str, &oteryn_error_codes::Line<'_>),
) {
    for diagnostic in diagnostics {
        let detail = format!(
            "state=unavailable source={} reason={:?} unavailable_source_hooks={:?}",
            diagnostic.path, diagnostic.reason, diagnostic.unavailable_source_hooks
        );
        emit(
            PROCESS,
            &optional_template_refusal("activity_template", &detail),
        );
    }
}

fn optional_template_refusal<'a>(
    event: &'static str,
    detail: &'a str,
) -> oteryn_error_codes::Line<'a> {
    let mut line = oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "node", event)
        .detail(detail);
    if let Some(trace) = BOOT_TRACE.get() {
        line = line.trace(trace);
    }
    line
}

#[cfg(test)]
mod activity_template_tests {
    #[test]
    fn missing_soul_war_hook_is_an_optional_template_diagnostic() -> Result<(), String> {
        use crate::content::bosses::activity_template::{
            ActivityTemplateDiagnostic, ActivityTemplateRefusal,
        };

        let refusal = ActivityTemplateDiagnostic {
            path: "data-global/lib/quests/soul_war.lua".into(),
            reason: ActivityTemplateRefusal::SourceHookUnavailable,
            unavailable_source_hooks: vec!["SoulWarBossesDeath".into()],
        };
        let lines = oteryn_error_codes::capture(|| {
            super::report_activity_template_refusals(vec![refusal], oteryn_error_codes::emit);
        });
        assert_eq!(lines.len(), 1);
        let diagnostic = oteryn_error_codes::parse_line(&lines[0])
            .map_err(|error| format!("activity diagnostic: {error:?}"))?;
        assert_eq!(diagnostic.event, "activity_template");
        assert!(
            diagnostic.code.is_none(),
            "optional template refusals must not report a terminal Channel activation error"
        );
        assert_eq!(
            diagnostic.detail.as_deref(),
            Some(
                r#"state=unavailable source=data-global/lib/quests/soul_war.lua reason=SourceHookUnavailable unavailable_source_hooks=["SoulWarBossesDeath"]"#
            ),
        );
        Ok(())
    }
}
