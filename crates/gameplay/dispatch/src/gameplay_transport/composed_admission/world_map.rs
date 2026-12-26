#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EncounterIcons {
    echo_name: String,
    cradle: (u8, u8, std::num::NonZeroU8),
    torment: (String, u8, u8),
    shield: (String, u8, u8, u16),
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static ENCOUNTER_ICONS: std::sync::LazyLock<EncounterIcons> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/presentations/encounter-icons.json"
    ))
    .expect("invalid embedded presentations/encounter-icons.json")
});

#[cfg(test)]
#[test]
fn loads_encounter_icons() {
    assert!(!ENCOUNTER_ICONS.echo_name.is_empty() && !ENCOUNTER_ICONS.shield.0.is_empty());
}

use super::*;
#[path = "house_hireling_view.rs"]
mod house_hireling_view;

/// More columns and rows than any visibility rule reaches, its floor offsets included.
const VIEW_REACH: u16 = 32;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Bundle runtimes own positive z; entry fixtures retain their authored frame.
    pub(in crate::gameplay_transport) fn runtime_floor(&self, floor: i16) -> i16 {
        if self.bundle_map().is_some() {
            oteryn_protocol_oteryn::world_spatial::runtime_floor(floor)
        } else {
            floor
        }
    }

    /// MAP-CUTOVER-1b: the map view of a bundle World, which its movement cells carry; `None`
    /// on a fixture World.
    pub(in crate::gameplay_transport) fn bundle_map(&self) -> Option<&crate::map::boot::BundleMap> {
        match self.movement_cells().index() {
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
                Some(index.map())
            }
            _ => None,
        }
    }

    pub(in crate::gameplay_transport) fn observation(
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: runtime.content_pin().client_artifact_digest(),
            actor_position: ActorPosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        }
    }

    pub(in crate::gameplay_transport) fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: runtime.content_pin().client_artifact_digest(),
            actor_position: self.wire_position_frame(runtime)?.project(position)?,
        })
    }

    pub(in crate::gameplay_transport) async fn observe_actor_position(
        &self,
        actor: ExactActorRef,
    ) -> Option<WorldSpatialObservation> {
        let wait = wait_runtime(RuntimeUser::View);
        let mut runtime = wait.held(self.runtime.lock().await);
        if let Some((_, state)) = runtime.house_observer(actor).ok()? {
            return self.wire_observation(
                &runtime,
                crate::foundation::MovementLocalPosition {
                    x: state.position.x,
                    y: state.position.y,
                    floor: state.position.floor,
                },
            );
        }
        let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context() {
            return None;
        }
        self.wire_observation(&runtime, snapshot.position())
    }

    pub(in crate::gameplay_transport) async fn observe_channel_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<world_spatial::ChannelEntities> {
        self.observe_channel_entities_projected(actor, false).await
    }

    pub(in crate::gameplay_transport) async fn observe_channel_entities_projected(
        &self,
        actor: ExactActorRef,
        forecasts: bool,
    ) -> Option<world_spatial::ChannelEntities> {
        use world_spatial::VisibleKind;
        let own_session = if forecasts {
            self.runtime.lock().await.positioned_player_session(actor)
        } else {
            None
        };
        let equipment = if let Some(session) = own_session {
            self.observe_movement_equipment(actor, session).await
        } else {
            None
        };
        let source_world = self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some());
        // A World Bundle answers from its own doors; nothing is copied for it.
        let legacy = if forecasts && !source_world && self.bundle_map().is_none() {
            self.door.lock().await.blocking_cells().clone()
        } else {
            std::collections::BTreeSet::new()
        };
        let wait = wait_runtime(RuntimeUser::View);
        let runtime = wait.held(self.runtime.lock().await);
        let states = self.states.spell_states.lock().await;
        let now = self.owner_now();
        if let Some(mut view) =
            house_hireling_view::entities(&runtime, actor, self.owner_now().get() / 1_000).ok()?
        {
            view.entities.retain(|entry| {
                !states.player_ref_hidden_from(
                    &runtime,
                    actor,
                    world_spatial::EntityRef {
                        identity: entry.identity,
                        generation: entry.generation,
                    },
                    now,
                )
            });
            self.states.staff_world.filter(actor, &mut view);
            view.lights =
                house_hireling_view::lights(&runtime, &states, actor, &view.entities, now.get())
                    .ok()?;
            return Some(view);
        }
        let frame = self.wire_position_frame(&runtime)?;
        let at = runtime.read_actor_position(actor).ok()?.position();
        // Everything below is limited to the observer's screen by `in_view`.
        let visible = runtime.visible_entities_near(at, VIEW_REACH);
        if !visible.players.iter().any(|entry| entry.actor == actor) {
            return None;
        }
        let origin =
            crate::movement::interest::VisibilityPosition::new(at.x, at.y, at.floor).ok()?;
        let in_view = |position: crate::foundation::MovementLocalPosition| {
            crate::movement::interest::VisibilityPosition::new(
                position.x,
                position.y,
                position.floor,
            )
            .is_ok_and(|position| {
                crate::movement::interest::VisibilitySettings::REFERENCE.can_see(origin, position)
            })
        };
        let mut corpses = item_ref_admission::visible_corpses_near(
            &runtime,
            self.active_generation,
            at,
            VIEW_REACH,
        );
        let corpse_identities: std::collections::BTreeSet<_> =
            corpses.iter().map(|corpse| corpse.identity).collect();
        let held_targets = self.states.attack.lock().await.kills().held_targets();
        // A lethal slot can reach visibility before reward ingress. After projection,
        // the reward queue or native source pin owns it until the committed body is bound.
        let mut pending_deaths = std::collections::BTreeMap::new();
        for entry in held_targets
            .into_iter()
            .chain(runtime.pending_source_corpse_actor())
            .filter_map(|target| runtime.projected_death_actor(target))
            .chain(visible.settling_creatures.iter().copied().filter(|entry| {
                let target = entry.actor;
                in_view(entry.position)
                    && !runtime.is_tibiadrome(target)
                    && runtime.soulpit_variant(target).is_none()
                    && (runtime
                        .source_creature_death_pending(target)
                        .unwrap_or(false)
                        || runtime.companion_snapshot_including_dead(target).is_ok_and(
                            |creature| {
                                let policy = &creature.state.policy;
                                let rewards = self.reward_table();
                                creature.state.master.is_none()
                                    && !policy.is_familiar
                                    && rewards
                                        .row(&policy.definition_key)
                                        .ok()
                                        .or_else(|| {
                                            rewards.reward_boss_corpse(&policy.definition_key)
                                        })
                                        .is_some_and(|row| row.corpse_item.is_some())
                            },
                        ))
            }))
        {
            if in_view(entry.position)
                && !corpse_identities.contains(&entry.actor.corpse_identity())
                && !runtime.contains_live_creature(entry.actor)
            {
                pending_deaths.insert(entry.actor.placement_identity(), entry);
            }
        }
        // With the list on nobody waits to see a death: the creature leaves at once and its body
        // lies there from memory until the commit binds the corpse Item to it.
        if self.states.journal.get().is_some() {
            pending_deaths.retain(|_, dead| match self.left_by(&runtime, dead) {
                Ok(body) => {
                    corpses.extend(body);
                    false
                }
                Err(super::super::list_corpse::NotKnown) => true,
            });
        }
        // Use the wire interest owner's exact floor/rectangle rules before cloning
        // health/policy and reading conditions. A full World has tens of thousands
        // of distant creatures; none need per-connection enrichment.
        // Reuse the same spell-state guard for visibility, source icons and
        // LIGHTS; never reacquire the held mutex during this projection.
        // Both censuses once per view and only of the players around the observer: the whole
        // Channel read for each of N observers would cost N times N.
        let census = runtime.positioned_players_near(at, VIEW_REACH, true).ok();
        let members = first_by_key(
            census
                .iter()
                .flatten()
                .map(|(actor, _, session)| (slot_key(*actor), *session)),
        );
        let in_control = first_by_key(
            runtime
                .positioned_players_near(at, VIEW_REACH, false)
                .iter()
                .flatten()
                .map(|(actor, _, session)| (slot_key(*actor), *session)),
        );
        let timira = visible
            .players
            .iter()
            .any(|player| timira_charge_room(player.position) && in_view(player.position))
            .then(|| self.states.quest_sessions.lock().ok())
            .flatten();
        let unix_seconds = super::super::npc_trade_command::unix_ms_now() / 1_000;
        let sees_invisible = self.states.staff_world.group(actor) >= 4;
        let mut entities = (visible
            .players
            .iter()
            .map(|entry| (VisibleKind::Player, entry)))
        .chain(
            visible
                .creatures
                .iter()
                .map(|entry| (VisibleKind::Creature, entry)),
        )
        .chain(
            pending_deaths
                .values()
                .map(|entry| (VisibleKind::PendingDeath, entry)),
        )
        .chain(visible.npcs.iter().map(|entry| (VisibleKind::Npc, entry)))
        .filter(|(_, entry)| in_view(entry.position))
        .filter(|(_, entry)| !states.player_hidden_from(&runtime, actor, entry.actor, now))
        // Crystal player.cpp canSeeCreature: nobody but staff sees an invisible creature.
        .filter(|(kind, entry)| {
            sees_invisible
                || *kind != VisibleKind::Creature
                || states.native_actor_invisible(&runtime, entry.actor, None, now) != Some(true)
        })
        .map(|(kind, entry)| {
            let creature = runtime.companion_snapshot(entry.actor).ok();
            let player_state = if kind == VisibleKind::Player {
                members
                    .get(&slot_key(entry.actor))
                    .and_then(|session| states.get(&runtime, entry.actor, *session))
            } else {
                None
            };
            let health = match kind {
                VisibleKind::Player => player_state.map(|state| {
                    let vitals = state.vitals();
                    (i64::from(vitals.health), i64::from(vitals.max_health))
                }),
                VisibleKind::Creature => runtime
                    .creature_combat_facts(entry.actor, now.get() / 1_000)
                    .ok()
                    .map(|facts| (facts.health, facts.maximum_health)),
                _ => None,
            };
            let health_percent = health
                .filter(|(_, maximum)| *maximum > 0)
                .and_then(|(current, maximum)| {
                    let percent = i128::from(current) * 100 / i128::from(maximum);
                    u8::try_from(percent.clamp(i128::from(current > 0), 100)).ok()
                })
                .unwrap_or(100);
            // Crystal protocolgame.cpp AddCreature: a creature with hidden health shows neither
            // its name nor its health. Every client gets a full bar in its place; one that
            // selected capability 803 is told to draw none.
            let health_hidden = kind == VisibleKind::Creature
                && creature
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.state.policy.flags.health_hidden);
            let health_percent = if health_hidden && health_percent > 0 {
                100
            } else {
                health_percent
            };
            let icons = source_icons(
                &runtime,
                kind,
                entry.actor,
                in_control.get(&slot_key(entry.actor)).copied(),
                player_state.and_then(|state| state.soul_war_torment_icon_count()),
                timira.as_ref().is_some_and(|sessions| {
                    timira_charge_room(entry.position)
                        && members
                            .get(&slot_key(entry.actor))
                            .and_then(|session| {
                                let session = *session;
                                let copy = sessions.get(&session)?.copy.as_ref()?;
                                let shared =
                                    self.states.quest_callbacks.timira_shared_charge_active(
                                        &runtime,
                                        entry.actor,
                                        session,
                                        now.get(),
                                    );
                                Some(timira_red_shield(copy.tracks(), unix_seconds, shared))
                            })
                            .unwrap_or(false)
                }),
            );
            world_spatial::ChannelEntity {
                source_icons: if health_hidden {
                    icons.with_health_hidden()
                } else {
                    icons
                },
                motion: runtime.actor_motion(entry.actor).map(
                    |(translation_revision, step_duration_ms, mount_look_type, _)| {
                        oteryn_protocol_oteryn::actor_motion::ActorMotion {
                            translation_revision,
                            step_duration_ms,
                            mount_look_type,
                            prewalk_ms: [0; 8],
                        }
                    },
                ),
                display_name: creature.as_ref().and_then(|snapshot| {
                    oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(
                        if runtime.echo_variant(entry.actor)
                            == Some(crate::domain::echo_warden::EchoVariant::Warden)
                        {
                            &ENCOUNTER_ICONS.echo_name
                        } else {
                            &snapshot.state.policy.display_name
                        },
                    )
                    .ok()
                }),
                health_percent,
                direction: match runtime
                    .read_actor_position(entry.actor)
                    .ok()
                    .and_then(|at| at.facing())
                {
                    Some(crate::foundation::MovementFacing::North) => StepDirection::North,
                    Some(crate::foundation::MovementFacing::East) => StepDirection::East,
                    Some(crate::foundation::MovementFacing::West) => StepDirection::West,
                    Some(crate::foundation::MovementFacing::South) | None => StepDirection::South,
                },
                kind,
                identity: entry.actor.placement_identity(),
                generation: entry.generation,
                position: ActorPosition {
                    x: entry.position.x,
                    y: entry.position.y,
                    floor: entry.position.floor,
                },
                revision: entry.revision,
            }
        })
        .chain(corpses)
        .chain(self.source_volatile_entities(&runtime))
        .map(|entry| frame.project_entity(entry))
        .collect::<Option<Vec<_>>>()?;
        if let Some(own_session) = own_session
            && let Some(own) = entities
                .iter_mut()
                .find(|entry| entry.identity == actor.placement_identity())
            && let Some(motion) = &mut own.motion
        {
            let (none, doors);
            let blocking: &dyn crate::map::floor::CellBlocker = if source_world {
                none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
                &none
            } else if let Some(map) = self.bundle_map() {
                doors = crate::map::floor::BundleDoors(&map.facts);
                &doors
            } else {
                &legacy
            };
            let door_access = super::super::paced_movement::PlayerDoorAccess {
                inner: blocking,
                level: states
                    .get(&runtime, actor, own_session)
                    .map(|state| state.character_facts().level),
                states: &self.states,
                session: own_session,
            };
            let blocking = super::super::pvp_live::PvpBlocker {
                inner: &door_access,
                cells: self.movement_cells(),
                blocked: super::super::pvp_live::pz_blocked(&states, actor, own_session, now),
            };
            motion.prewalk_ms = super::super::actor_spell::actor_movement::prewalk_forecast(
                &runtime,
                &states,
                self.movement_cells(),
                actor,
                own_session,
                now.get(),
                equipment
                    .as_ref()
                    .and_then(|read| read.current_delta(&runtime, &states, actor, own_session)),
                &blocking,
            );
        }
        // CLOCK-1 (§11.4): an actor's light is its brightest current LIGHT condition, from the
        // runtime actor-condition owner (players and creatures) and, for a player, its spell
        // state and its ridden mount, read under the same runtime lock (lock order: runtime, then
        // spell_states). A store whose owner time is ahead of `now_us` gives no light. Equipped
        // items and monster content carry no light source yet, so they add none. The census
        // includes players whose control was lost: they stay visible during reconnect grace, so
        // their light stays too.
        let now_us = self.owner_now().get();
        let mut lights = world_spatial::EntityLights::new();
        if let Some(census) = census {
            let actors = census
                .into_iter()
                .map(|(actor, position, session)| (actor, position.position(), Some(session)))
                .chain(
                    visible
                        .creatures
                        .iter()
                        .map(|entry| (entry.actor, entry.position, None)),
                );
            for (actor, position, session) in actors {
                if !in_view(position) {
                    continue;
                }
                let spell = session
                    .and_then(|session| states.get(&runtime, actor, session))
                    .map(|state| state.owned_conditions())
                    .filter(|conditions| conditions.accepts_time(now_us))
                    .and_then(|conditions| conditions.light_at(now_us));
                let owned = runtime
                    .actor_conditions_at(actor, session, now_us)
                    .ok()
                    .and_then(|conditions| conditions.light_at(now_us));
                let mount = session
                    .and_then(|_| runtime.actor_motion(actor))
                    .and_then(|(_, _, look_type, _)| crate::world_clock::mount_light(look_type))
                    .map(|(level, color)| (level, Some(color)));
                if let Some((level, color)) =
                    crate::world_clock::brightest_light([spell, owned, mount])
                {
                    lights.insert(
                        actor.placement_identity(),
                        world_spatial::EntityLight { level, color },
                    );
                }
            }
        }
        let mut view = world_spatial::ChannelEntities {
            content_generation: runtime.content_pin().client_artifact_digest(),
            observer: actor.placement_identity(),
            entities,
            lights,
            observed_at_ms: now_us / 1_000,
        };
        self.states.staff_world.filter(actor, &mut view);
        Some(view)
    }
}

/// Names an actor inside the one runtime scope and generation a view is taken from.
const fn slot_key(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

/// Each key with its first value, as a search of the list from its start finds it.
fn first_by_key<K: Ord, V>(
    list: impl IntoIterator<Item = (K, V)>,
) -> std::collections::BTreeMap<K, V> {
    let mut first = std::collections::BTreeMap::new();
    for (key, value) in list {
        first.entry(key).or_insert(value);
    }
    first
}

/// Source metadata is projected under the same current physical-owner lock as
/// position and health. It carries no authority to change the source state. `session` is the
/// player's while it holds control.
fn source_icons(
    runtime: &ChannelRuntimeV1,
    kind: world_spatial::VisibleKind,
    actor: ExactActorRef,
    session: Option<GameSessionId>,
    torment: Option<u16>,
    red_shield: bool,
) -> oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        NativeCreatureIcon, NativeCreatureIcons, SoulpitCreatureIcon,
    };
    let icons: Vec<_> = match kind {
        world_spatial::VisibleKind::Player => {
            let keys = runtime.rotten_blood_keyed_icons(actor).unwrap_or_default();
            let hazard = session.and_then(|session| {
                oteryn_gameplay_combat::hazard::effective_level(runtime, actor, session)
            });
            project_player_source_icons(keys, hazard, torment, red_shield)
        }
        world_spatial::VisibleKind::Creature
            if runtime.matches_live_creature_identity(
                actor,
                crate::gameplay_transport::kill_reward::cradle_boss().as_bytes(),
            ) =>
        {
            use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
            match runtime.encounter_damage_rule(actor) {
                Some(EncounterDamageRule::Reduction { percent })
                    if percent >= ENCOUNTER_ICONS.cradle.2.get() =>
                {
                    vec![NativeCreatureIcon {
                        category: ENCOUNTER_ICONS.cradle.0,
                        id: ENCOUNTER_ICONS.cradle.1,
                        count: u16::from(percent / ENCOUNTER_ICONS.cradle.2.get()),
                    }]
                }
                _ => Vec::new(),
            }
        }
        world_spatial::VisibleKind::Creature => runtime
            .soulpit_variant(actor)
            .and_then(|tag| SoulpitCreatureIcon::from_stack(tag.stack as u8).ok())
            .map(|icon| NativeCreatureIcon {
                category: 1,
                id: icon.icon(),
                count: u16::from(icon.count()),
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    NativeCreatureIcons::new(&icons).unwrap_or_default()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TimiraBonus {
    #[serde(rename = "water_x")]
    _water_x: serde::de::IgnoredAny,
    #[serde(rename = "water_y")]
    _water_y: serde::de::IgnoredAny,
    corruption_x: [i32; 2],
    corruption_y: [i32; 2],
    #[serde(rename = "passage_x")]
    _passage_x: serde::de::IgnoredAny,
    #[serde(rename = "passage_y")]
    _passage_y: serde::de::IgnoredAny,
    #[serde(rename = "water_gate")]
    _water_gate: serde::de::IgnoredAny,
    #[serde(rename = "corruption_gate")]
    _corruption_gate: serde::de::IgnoredAny,
    #[serde(rename = "duration_us")]
    _duration_us: serde::de::IgnoredAny,
    #[serde(rename = "open")]
    _open: serde::de::IgnoredAny,
    #[serde(rename = "closed")]
    _closed: serde::de::IgnoredAny,
    #[serde(rename = "water_minimum")]
    _water_minimum: serde::de::IgnoredAny,
    #[serde(rename = "water_floor")]
    _water_floor: serde::de::IgnoredAny,
    #[serde(rename = "corruption_minimum")]
    _corruption_minimum: serde::de::IgnoredAny,
    corruption_floor: i16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static TIMIRA: std::sync::LazyLock<TimiraBonus> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid embedded quests/timira-bonus.json")
});

#[cfg(test)]
#[test]
fn loads_timira() {
    assert!(
        TIMIRA.corruption_x[0] <= TIMIRA.corruption_x[1]
            && TIMIRA.corruption_y[0] <= TIMIRA.corruption_y[1]
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TimiraShield {
    room: String,
    charges: String,
    at: String,
    stage: i64,
    charges_range: [i64; 2],
    seconds: i64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static SHIELD: std::sync::LazyLock<TimiraShield> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-shield.json"
    ))
    .expect("invalid embedded quests/timira-shield.json")
});

#[cfg(test)]
#[test]
fn loads_shield() {
    assert!(SHIELD.charges_range[0] < SHIELD.charges_range[1] && SHIELD.seconds > 0);
}

fn timira_charge_room(at: crate::foundation::MovementLocalPosition) -> bool {
    at.floor == TIMIRA.corruption_floor
        && (TIMIRA.corruption_x[0]..=TIMIRA.corruption_x[1]).contains(&at.x)
        && (TIMIRA.corruption_y[0]..=TIMIRA.corruption_y[1]).contains(&at.y)
}

// Crystal actions_boss_timira_fight.lua:14 and 345–366.
fn timira_red_shield(
    tracks: &std::collections::BTreeMap<String, i64>,
    now: i64,
    shared: Option<bool>,
) -> bool {
    shared.unwrap_or_else(|| {
        tracks.get(&SHIELD.room) == Some(&SHIELD.stage)
            && tracks.get(&SHIELD.charges).is_some_and(|charges| {
                (SHIELD.charges_range[0]..SHIELD.charges_range[1]).contains(charges)
            })
    }) && tracks
        .get(&SHIELD.at)
        .is_some_and(|at| *at > 0 && (0..SHIELD.seconds).contains(&now.saturating_sub(*at)))
}

// All source keys must be combined before Creature's three-icon wire bound.
fn project_player_source_icons(
    keys: [Option<(&'static str, u8, u8, u16)>; 4],
    hazard: Option<u16>,
    torment: Option<u16>,
    red_shield: bool,
) -> Vec<oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon> {
    use oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon;
    let mut keyed: Vec<_> = keys
        .into_iter()
        .flatten()
        .chain(
            hazard
                .filter(|count| *count != 0)
                .map(|count| ("hazard", 0, 22, count)),
        )
        .chain(torment.filter(|count| *count != 0).map(|count| {
            (
                ENCOUNTER_ICONS.torment.0.as_str(),
                ENCOUNTER_ICONS.torment.1,
                ENCOUNTER_ICONS.torment.2,
                count,
            )
        }))
        .chain(red_shield.then_some((
            ENCOUNTER_ICONS.shield.0.as_str(),
            ENCOUNTER_ICONS.shield.1,
            ENCOUNTER_ICONS.shield.2,
            ENCOUNTER_ICONS.shield.3,
        )))
        .collect();
    // Crystal Creature::icons is std::map<string,CreatureIcon>; the protocol
    // takes its first three entries, including distinct keys sharing an ID.
    keyed.sort_unstable_by_key(|(key, _, _, _)| *key);
    keyed
        .into_iter()
        .take(3)
        .map(|(_, category, id, count)| NativeCreatureIcon {
            category,
            id,
            count,
        })
        .collect()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod source_icon_tests {
    use super::project_player_source_icons;
    #[test]
    fn srx3_general_hazard_merges_lexical_keys_before_first_three() {
        let actual = project_player_source_icons(
            [
                Some(("agony-stacks", 0, 2, 0)),
                Some(("rotten-area", 0, 17, 100)),
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            None,
            false,
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 2, 0), (0, 22, 12), (0, 17, 100)]);
    }
    #[test]
    fn srx3_general_and_rotten_hazard_keep_distinct_source_keys() {
        let actual = project_player_source_icons(
            [
                None,
                None,
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            None,
            false,
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 22, 12), (0, 22, 4), (0, 2, 0)]);
    }

    #[test]
    fn srx3_torment_hazard_and_rotten_share_one_lexical_first_three() {
        let actual = project_player_source_icons(
            [
                Some(("agony-stacks", 0, 2, 0)),
                Some(("rotten-area", 0, 17, 100)),
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            Some(24),
            false,
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 2, 0), (0, 2, 24), (0, 22, 12)]);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_map_member_tests.rs"]
mod member_tests;
