//! Core part of `gameplay_transport::monster_profile_cycle::physical_spell`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicalContent {
    pub mushroom: &'static str,
    pub curse: &'static str,
    pub hunter_arrow: &'static str,

    #[serde(borrow)]
    pub callback_damage: Vec<&'static str>,
    pub arrow: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PHYSICAL: std::sync::LazyLock<PhysicalContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/combat/physical-spells.json"
    ))
    .expect("invalid combat/physical-spells content")
});

#[test]
fn load_physical_content() {
    assert!(!PHYSICAL.callback_damage.is_empty());
}

pub mod composed;
pub mod phosphorus_field;
pub mod smelly_reader;

use super::*;
use crate::creature_auto_attack::AttackFacts;
use crate::creature_auto_attack::CurrentConditionPolicy;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_damage_spell::SpellCombatFacts;
use crate::creature_damage_spell::SpellSource;
use crate::creature_damage_spell::SpellWorldReader;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::RuntimeWorkStamp;
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;
pub use phosphorus_field::cures_phosphorus;
pub use phosphorus_field::project as project_phosphorus_field;
pub use smelly_reader::prepare_smelly_reader;
use std::collections::BTreeMap;

pub enum SourceDraw {
    Callback(
        oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeCallbackStage,
    ),
    Omrafir(crate::content::native_omrafir::QualifiedOmrafirBeamStage),
}

pub struct CurrentTarget<'native> {
    pub native: &'native NativeGameplayState,
    pub source_draw: Option<SourceDraw>,
    pub retained_caster: Option<oteryn_gameplay_entities::NativeRetainedCallbackCaster>,
    pub stamp: RuntimeWorkStamp,
    pub players: Vec<(ExactActorRef, GameSessionId)>,
    pub issuer: ExactActorRef,
    pub element: Option<String>,
    pub facing: Facing,
    pub facts: Vec<SpellCombatFacts>,
    pub tiles: BTreeMap<(i32, i32, i16), Option<bool>>,
    pub source_damage: Vec<(
        ExactActorRef,
        crate::gameplay_transport::soul_war_callbacks::QualifiedThirdTaintPolicy,
    )>,
}

impl CurrentTarget<'_> {
    pub fn event_players(&self) -> &[(ExactActorRef, GameSessionId)] {
        &self.players
    }

    pub fn source_visual_positions(&self) -> Vec<MovementLocalPosition> {
        self.tiles
            .iter()
            .filter_map(|(&(x, y, floor), allowed)| {
                (*allowed == Some(true)).then_some(MovementLocalPosition { x, y, floor })
            })
            .collect()
    }
}

impl SpellWorldReader for CurrentTarget<'_> {
    fn source_damage_draw(
        &mut self,
        minimum: u32,
        maximum: u32,
        draw: u64,
        target: Option<ExactActorRef>,
    ) -> Result<Option<u32>, crate::creature_auto_attack::AttackError> {
        let Some(stage) = &self.source_draw else {
            return Ok(None);
        };
        let (source_minimum, source_maximum, per_target) = match stage {
            SourceDraw::Callback(stage) => (
                stage.minimum(),
                stage.maximum(),
                PHYSICAL
                    .callback_damage
                    .contains(&stage.parent().entry().creature.key.as_str()),
            ),
            SourceDraw::Omrafir(stage) => (stage.minimum(), stage.maximum(), false),
        };
        if minimum != source_minimum || maximum != source_maximum {
            return Err(crate::creature_auto_attack::AttackError::InvalidSource);
        }
        if target.is_some() && !per_target {
            return Ok(None);
        }
        oteryn_gameplay_domain::domain::source_normal_draw::source_normal_draw(
            draw, minimum, maximum,
        )
        .map(Some)
        .ok_or(crate::creature_auto_attack::AttackError::InvalidSource)
    }
    fn source_combat_component_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        magnitude: u32,
        now: u64,
        stamp: RuntimeWorkStamp,
    ) -> Option<u32> {
        if stamp != self.stamp || issuer != self.issuer {
            return None;
        }
        let policy = &self
            .source_damage
            .iter()
            .find(|(actor, _)| *actor == target)?
            .1;
        let result =
            match (&self.retained_caster, &self.source_draw) {
                (Some(caster), Some(SourceDraw::Callback(stage))) => {
                    policy.apply_retained(runtime, issuer, target, now, magnitude, caster, stage)
                }
                (None, None)
                    if self.element.as_deref() == Some("life_drain")
                        && runtime.companion_snapshot_including_dead(issuer).is_ok_and(
                            |source| source.state.policy.definition_key == PHYSICAL.mushroom,
                        ) =>
                {
                    policy.apply_registered_mushroom(runtime, issuer, target, now, magnitude)
                }
                _ => policy.apply(runtime, issuer, target, now, magnitude),
            };
        #[cfg(any(test, feature = "test-support"))]
        if result.is_none()
            && matches!(&self.source_draw,Some(SourceDraw::Callback(stage)) if stage.parent().entry().creature.key == "oteryn:creature.foam_stalker")
        {
            eprintln!(
                "SRX3_RETAINED_FOAM_COMPONENT refused exact_live_lookup={} registered={:?} raw={magnitude}",
                runtime.borrow_exact_actor_lookup().contains(issuer),
                runtime.source_creature_is_registered(issuer)
            );
        }
        result
    }
    fn native_gameplay<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<&'a NativeGameplayState> {
        (runtime.content_pin().server_artifact_digest() == self.native.source_digest())
            .then_some(self.native)
    }

    fn current_players(
        &mut self,
        _: &ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        (stamp == self.stamp).then(|| self.players.clone())
    }

    fn current_facing(
        &mut self,
        _: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        stamp: RuntimeWorkStamp,
    ) -> Option<Facing> {
        (stamp == self.stamp && issuer == self.issuer).then_some(self.facing)
    }

    fn tile_allowed(
        &mut self,
        _: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        x: i32,
        y: i32,
        floor: i16,
        stamp: RuntimeWorkStamp,
    ) -> Option<bool> {
        (stamp == self.stamp && issuer == self.issuer)
            .then(|| self.tiles.get(&(x, y, floor)).copied().flatten())
            .flatten()
    }

    fn combat(
        &mut self,
        _: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        stamp: RuntimeWorkStamp,
    ) -> Option<SpellCombatFacts> {
        if stamp != self.stamp || issuer != self.issuer || element != self.element.as_deref() {
            return None;
        }
        self.facts
            .iter()
            .find(|facts| facts.attack.target == target && facts.attack.session == session)
            .cloned()
    }
}

// Same-transaction strong World membership; never authorize party membership from the actor cache.
pub type ReferenceParties = BTreeMap<[u8; 16], Vec<(MovementLocalPosition, u32)>>;

pub fn record_native_player_hit(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    source: Option<ExactActorRef>,
    (target, session): (ExactActorRef, GameSessionId),
    hit: &crate::player_lethal::PlayerDamageReceipt,
    now: u64,
) {
    if hit.applied == 0 {
        return;
    }
    if let Some(source) = source {
        attack.kills().boss_damage_received(
            runtime,
            source,
            target,
            session,
            u64::from(hit.applied),
            hit.vitals_revision,
        );
    }
    attack.record_player_hit_taken(
        runtime,
        states,
        target,
        session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
    );
}

pub fn record_hits(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    source: Option<ExactActorRef>,
    players: &[(ExactActorRef, GameSessionId)],
    outcome: crate::creature_damage_spell::SpellOutcome,
    now: u64,
) {
    for (target, hit) in outcome.targets {
        if let Ok(hit) = hit
            && let Some(damage) = hit.damage.filter(|damage| damage.applied > 0)
            && let Some((_, session)) = players.iter().find(|(actor, _)| *actor == target)
        {
            record_native_player_hit(
                runtime,
                states,
                attack,
                source,
                (target, *session),
                &damage,
                now,
            );
        }
    }
}

pub enum SourceShape<'a> {
    Spell(&'a SpellSource),
    Composed(&'a crate::creature_damage_spell::composed::ComposedSource),
}

impl SourceShape<'_> {
    fn spell(&self) -> Option<&SpellSource> {
        match self {
            Self::Spell(source) => Some(source),
            Self::Composed(source) => source.primary_source(),
        }
    }
    pub fn creature_key(&self) -> &str {
        match self {
            Self::Spell(source) => &source.creature_key,
            Self::Composed(source) => source.creature_key(),
        }
    }
    pub fn element(&self) -> Option<&str> {
        self.spell().and_then(|source| source.element.as_deref())
    }
    fn reference_level_overrides(&self) -> &[crate::content::ProjectV2ReferenceLevelOverride] {
        self.spell()
            .map_or(&[], |source| source.reference_level_overrides.as_slice())
    }
    fn has_area(&self) -> bool {
        match self {
            Self::Spell(source) => source.area.is_some(),
            Self::Composed(source) => source.details().area.is_some(),
        }
    }
    fn is_ghulosh_beam(&self) -> bool {
        matches!(self, Self::Spell(source) if source.area.is_some()
            && source.ability.key == crate::content::bosses::activity_template::library::DEATH_BEAM)
    }
    fn allows_empty_players(&self) -> bool {
        match self {
            Self::Spell(source) => source.appearance_cast || self.is_ghulosh_beam(),
            Self::Composed(_) => true,
        }
    }
    pub fn cast_center(
        &self,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<MovementLocalPosition, crate::creature_auto_attack::AttackError> {
        match self {
            Self::Spell(source) => source.cast_center(from, to, facing),
            Self::Composed(source) => source.cast_center(from, to, facing),
        }
    }
    pub fn target_tiles(
        &self,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<Vec<(i32, i32, i16)>, crate::creature_auto_attack::AttackError> {
        match self {
            Self::Spell(source) => source.target_tiles(from, to, facing),
            Self::Composed(source) => source.target_tiles(from, to, facing),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_composed_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &crate::creature_damage_spell::composed::ComposedSource,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
) -> Option<CurrentTarget<'native>> {
    prepare_source_reader(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        SourceShape::Composed(source),
        proposal,
        parties,
        now,
        stamp,
        false,
        None,
        None,
    )
    .await
}

// A known blocked/absent source cell can complete a proposal as a refusal.
// Missing current DATA or a lost transaction must retain it before any HP write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparationError {
    Refused,
    Unavailable,
}

#[allow(clippy::too_many_arguments)]
async fn prepare_source_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: SourceShape<'_>,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
    chain_candidates: bool,
    chain_origin: Option<MovementLocalPosition>,
    callback: Option<&oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast::CallbackStagePlan>,
) -> Option<CurrentTarget<'native>> {
    prepare_source_reader_checked(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        source,
        proposal,
        parties,
        now,
        stamp,
        chain_candidates,
        chain_origin,
        callback,
    )
    .await
    .ok()
}

pub fn source_facing(
    states: &ChannelSpellStates,
    issuer: ExactActorRef,
    physical_facing: Option<crate::foundation::MovementFacing>,
    retained: bool,
) -> Result<Facing, PreparationError> {
    let scheduled_facing =
        || {
            states.monster_melee.creature_ai.state(issuer).map(|state| {
                match state.attack_facing() {
                    crate::movement::CardinalStep::North => Facing::North,
                    crate::movement::CardinalStep::East
                    | crate::movement::CardinalStep::NorthEast
                    | crate::movement::CardinalStep::SouthEast => Facing::East,
                    crate::movement::CardinalStep::South => Facing::South,
                    crate::movement::CardinalStep::West
                    | crate::movement::CardinalStep::NorthWest
                    | crate::movement::CardinalStep::SouthWest => Facing::West,
                }
            })
        };
    let canonical_facing = physical_facing.map(|facing| match facing {
        crate::foundation::MovementFacing::North => Facing::North,
        crate::foundation::MovementFacing::East => Facing::East,
        crate::foundation::MovementFacing::South => Facing::South,
        crate::foundation::MovementFacing::West => Facing::West,
    });
    if retained {
        // The actual AI scheduler may have forgotten the dead actor. Its
        // registered canonical pose remains authoritative; create no new think.
        canonical_facing
            .or_else(scheduled_facing)
            .ok_or(PreparationError::Refused)
    } else {
        let scheduled = scheduled_facing().ok_or(PreparationError::Refused)?;
        Ok(canonical_facing.unwrap_or(scheduled))
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_source_reader_checked<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: SourceShape<'_>,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
    chain_candidates: bool,
    chain_origin: Option<MovementLocalPosition>,
    callback: Option<&oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast::CallbackStagePlan>,
) -> Result<CurrentTarget<'native>, PreparationError> {
    let retained = callback.is_some_and(|plan| {
        matches!((plan.retained_caster(),plan.native_stage()),(Some(caster),Some(stage))
            if caster.matches_stage(runtime,proposal.issuer,stage))
    });
    if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key().as_bytes())
        && !retained
    {
        return Err(PreparationError::Refused);
    }
    let Ok(census) = runtime.positioned_melee_player_rows() else {
        return Err(PreparationError::Refused);
    };
    let (Ok(from), Ok(to)) = (
        runtime.read_actor_position(proposal.issuer),
        runtime.read_actor_position(proposal.target),
    ) else {
        return Err(PreparationError::Refused);
    };
    let anchor = match callback {
        Some(plan) => plan
            .anchor_position(runtime)
            .map_err(|_| PreparationError::Refused)?,
        None => None,
    };
    let physical_facing = from.facing();
    let directional_anchor =
        callback.is_some_and(|plan| plan.source().uses_captured_directional_position());
    let from = if directional_anchor {
        from.position()
    } else {
        anchor.unwrap_or(from.position())
    };
    let to = anchor.unwrap_or(to.position());
    let facing = source_facing(states, proposal.issuer, physical_facing, retained)?;
    let (Ok(center), Ok(mut cast_tiles)) = (
        source.cast_center(from, to, Some(facing)),
        source.target_tiles(from, to, Some(facing)),
    ) else {
        return Err(PreparationError::Refused);
    };
    let area = source.has_area();
    let mut tiles = BTreeMap::new();
    if chain_candidates {
        let chain = source
            .spell()
            .and_then(|spell| spell.chain.as_ref())
            .ok_or(PreparationError::Refused)?;
        let reach = i64::from(chain.range_tiles) * i64::from(chain.max_targets);
        cast_tiles = census
            .iter()
            .filter_map(|(actor, _, session)| {
                session.as_ref()?;
                let position = runtime.read_actor_position(*actor).ok()?.position();
                (position.floor == to.floor
                    && (i64::from(position.x) - i64::from(to.x))
                        .abs()
                        .max((i64::from(position.y) - i64::from(to.y)).abs())
                        <= reach)
                    .then_some((position.x, position.y, position.floor))
            })
            .collect();
    } else if area && callback.is_none() {
        // Empty tiles do not receive a hit: requiring their mutable metadata
        // can retain an entire cast forever at a usable door or map boundary.
        // Composed casts also have authored creature callbacks, so retain their
        // occupied creature cells. The composed owner still checks each exact
        // named/side filter, top creature and combat admission before any hit.
        let composed = matches!(&source, SourceShape::Composed(_));
        let standing: std::collections::BTreeSet<_> = runtime
            .positioned_actors_around(cast_tiles.iter().copied(), true)
            .map_err(|_| PreparationError::Refused)?
            .into_iter()
            .filter(|(_, _, session)| session.is_some() || composed)
            .map(|(_, position, _)| {
                let at = position.position();
                (at.x, at.y, at.floor)
            })
            .collect();
        cast_tiles.retain(|&(x, y, floor)| {
            let occupied = standing.contains(&(x, y, floor));
            // The spell owner checks every authored cell. An empty cell has no
            // recipient; record that refusal instead of omitting its facts.
            if !occupied {
                tiles.insert((x, y, floor), Some(false));
            }
            occupied
        });
    }
    // Crystal combat.cpp:2337-2375 casts area sight from the cell next to
    // the chosen center in the direction of the caster, including diagonals.
    let sight_origin = (if area {
        area_sight_origin(from, center)
    } else {
        Some(chain_origin.unwrap_or(from))
    })
    .ok_or(PreparationError::Refused)?;
    for (x, y, floor) in cast_tiles {
        let at = MovementLocalPosition { x, y, floor };
        // An immutable source blocker is already a refusal. Do not require sight
        // through that blocker (or usable item metadata for a tile never admitted).
        if area
            && room
                .movement_cells()
                .spell_tiles()
                .lookup(
                    room.movement_cells().scope(),
                    crate::content::LogicalCell {
                        x,
                        y,
                        z: i32::from(at.floor),
                    },
                )
                .map_or_else(
                    |_| false,
                    |tile| {
                        tile.flags().block_projectile
                            || tile.flags().block_solid
                            || tile.flags().protection_zone
                            || tile.flags().floor_change
                    },
                )
        {
            tiles.insert((x, y, at.floor), Some(false));
            continue;
        }
        // Sight excludes its endpoints. An area needs the actual current tile too:
        // ground, PZ, floor changes and Item blockers come from the same transaction.
        let area_tile = if area {
            match map.read(runtime, at).await {
                Some(open) => open,
                None if directional_anchor
                    && map.source_tile_exists(runtime, at) == Some(false) =>
                {
                    tiles.insert((x, y, at.floor), Some(false));
                    continue;
                }
                None => return Err(PreparationError::Unavailable),
            }
        } else {
            true
        };
        map.read_sight(runtime, sight_origin, at).await;
        let allowed = match room.movement_cells().spell_tiles().lookup(
            room.movement_cells().scope(),
            crate::content::LogicalCell {
                x,
                y,
                z: i32::from(at.floor),
            },
        ) {
            Ok(tile) => !tile.flags().protection_zone && !tile.flags().floor_change,
            Err(crate::content::SpellTileLookupError::Absent) => false,
            Err(_) => return Err(PreparationError::Unavailable),
        };
        let steps = crate::durability::native_world_read::source_sight_steps(sight_origin, at)
            .map_err(|_| PreparationError::Refused)?;
        if steps
            .iter()
            .any(|(at, exempt)| !*exempt && !map.view().known(*at))
        {
            return Err(PreparationError::Unavailable);
        }
        let sight = area_tile && allowed && map.view().sight(sight_origin, at);
        tiles.insert((x, y, at.floor), Some(sight));
    }
    if !map.validate_transaction(runtime).await {
        return Err(PreparationError::Unavailable);
    }
    finish_source_reader(
        runtime,
        states,
        attack,
        room,
        native,
        source,
        proposal,
        parties,
        now,
        stamp,
        chain_candidates,
        callback,
        from,
        facing,
        census,
        tiles,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "bind the current actors to already qualified cast geometry"
)]
pub fn finish_source_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    source: SourceShape<'_>,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
    chain_candidates: bool,
    callback: Option<&oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast::CallbackStagePlan>,
    from: MovementLocalPosition,
    facing: Facing,
    census: Vec<(
        ExactActorRef,
        crate::foundation::MovementPositionSnapshot,
        Option<GameSessionId>,
    )>,
    tiles: BTreeMap<(i32, i32, i16), Option<bool>>,
) -> Result<CurrentTarget<'native>, PreparationError> {
    let area = source.has_area();
    let record = native
        .creature_records(source.creature_key())
        .next()
        .ok_or(PreparationError::Refused)?;
    let mut players = Vec::new();
    let mut facts = Vec::new();
    let mut source_damage = Vec::new();
    for (target, _, session) in &census {
        let Some(session) = *session else {
            continue;
        };
        let Ok((false, _, _)) = runtime.actor_staff_visibility(*target) else {
            continue;
        };
        if !area && !chain_candidates && *target != proposal.target {
            continue;
        }
        let Ok(position) = runtime.read_actor_position(*target) else {
            continue;
        };
        let to = position.position();
        if !tiles.contains_key(&(to.x, to.y, to.floor)) {
            continue;
        }
        if states.is_dead(*target)
            || states.has_pending_spell_commit(*target, session)
            || runtime.assert_actor_spell_unreserved(*target).is_err()
        {
            continue;
        }
        let Some(state) = states.get(runtime, *target, session) else {
            continue;
        };
        if callback
            .is_some_and(|plan| !plan.permits_player_vocation(state.character_facts().vocation))
        {
            continue;
        }
        let Ok(invisible) = state.owned_invisible_at(now) else {
            continue;
        };
        let Some(crate::content::ProjectV2AuthoringProfileData::Behavior(behavior)) =
            record.behavior.as_ref().map(|p| &p.data)
        else {
            continue;
        };
        let party_lowest = source
            .reference_level_overrides()
            .iter()
            .find(|area| {
                crate::creature_auto_attack::reference_level_area_contains(area, from)
                    && crate::creature_auto_attack::reference_level_area_contains(area, to)
            })
            .and_then(|area| {
                parties
                    .get(&target.placement_identity())
                    .and_then(|members| {
                        members
                            .iter()
                            .filter(|(position, _)| {
                                crate::creature_auto_attack::reference_level_area_contains(
                                    area, *position,
                                )
                            })
                            .map(|(_, level)| *level)
                            .min()
                    })
            });
        let Some((current, policy)) = current_player_combat_facts(
            runtime,
            states,
            attack,
            room,
            proposal.issuer,
            *target,
            session,
            now,
            source.element(),
            !invisible || behavior.targeting.sense_invisible,
            party_lowest,
        ) else {
            continue;
        };
        facts.push(current);
        source_damage.push((*target, policy));
        players.push((*target, session));
    }
    // Preserve the spell owner's bound after selecting the actual area, not the Channel roster.
    if (players.is_empty() && callback.is_none() && !source.allows_empty_players())
        || players.len() > 64
    {
        return Err(PreparationError::Refused);
    }
    Ok(CurrentTarget {
        native,
        retained_caster: callback.and_then(|plan| plan.retained_caster()).cloned(),
        source_draw: callback
            .and_then(|plan| plan.native_stage())
            .cloned()
            .map(SourceDraw::Callback)
            .or_else(|| match &source {
                SourceShape::Composed(source) => source
                    .omrafir_beam_stage()
                    .cloned()
                    .map(SourceDraw::Omrafir),
                _ => None,
            }),
        stamp,
        players,
        issuer: proposal.issuer,
        element: source.element().map(str::to_owned),
        facing,
        facts,
        tiles,
        source_damage,
    })
}

/// Shared current facts for a normal Creature spell or an explicit native event.
#[allow(
    clippy::too_many_arguments,
    reason = "actual source/target, current owners, selection and reference-party facts remain independent"
)]
pub fn current_player_combat_facts(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    issuer: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    now: u64,
    element: Option<&str>,
    visible: bool,
    party_lowest: Option<u32>,
) -> Option<(
    SpellCombatFacts,
    crate::gameplay_transport::soul_war_callbacks::QualifiedThirdTaintPolicy,
)> {
    if states.get(runtime, target, session)?.vitals().health == 0 {
        return None;
    }
    current_registered_player_combat_facts(
        runtime,
        states,
        attack,
        room,
        issuer,
        target,
        session,
        now,
        element,
        visible,
        party_lowest,
    )
}

/// Direct source Combat also reaches a registered HP0 target before its removal.
/// This reads current identity and protection; it does not authorize a new hit.
#[allow(
    clippy::too_many_arguments,
    reason = "actual source/target, current owners, selection and reference-party facts remain independent"
)]
pub fn current_registered_player_combat_facts(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    issuer: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    now: u64,
    element: Option<&str>,
    visible: bool,
    party_lowest: Option<u32>,
) -> Option<(
    SpellCombatFacts,
    crate::gameplay_transport::soul_war_callbacks::QualifiedThirdTaintPolicy,
)> {
    if !runtime.tibiadrome_combat_compatible(issuer, target) {
        return None;
    }
    let from = runtime.read_actor_position(issuer).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    let tile = |position: MovementLocalPosition| {
        room.movement_cells().spell_tiles().lookup(
            room.movement_cells().scope(),
            crate::content::LogicalCell {
                x: position.x,
                y: position.y,
                z: i32::from(position.floor),
            },
        )
    };
    let issuer_tile = tile(from).ok()?;
    let target_tile = tile(to).ok()?;
    let state = states.get(runtime, target, session)?;
    let protected = attack.creature_target_protection(
        runtime,
        target,
        session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
    )?;
    use crate::content::ReferenceResistanceKind as Kind;
    let kind = match element {
        Some("earth") => Some(Kind::Earth),
        Some("death") => Some(Kind::Death),
        Some("energy") => Some(Kind::Energy),
        Some("ice") => Some(Kind::Ice),
        Some("fire") => Some(Kind::Fire),
        Some("holy") => Some(Kind::Holy),
        Some("physical") => Some(Kind::Physical),
        Some("life_drain") => Some(Kind::LifeDrain),
        Some("mana_drain") => Some(Kind::ManaDrain),
        Some("drowning") => Some(Kind::Drown),
        // Undefined has no source-specific or absorbpercentall protection.
        Some("undefined") | None => None,
        _ => return None,
    };
    let facts = SpellCombatFacts {
        attack: AttackFacts {
            issuer,
            target,
            session,
            revision: state.revision(),
            visible,
            issuer_pz: issuer_tile.flags().protection_zone,
            target_pz: target_tile.flags().protection_zone,
            issuer_protected: false,
            target_protected: protected,
            defense: 0,
            armor: state.equipped_armor(),
            player_level: state.character_facts().level,
            reference_level_party_lowest: party_lowest,
        },
        multiplier_ppm: 1_000_000,
        equipment_protection: kind.and_then(|kind| state.equipped_element_protection(kind)),
        immune: false,
        condition_policy: Some(CurrentConditionPolicy {
            immunities: Vec::new(),
            base_speed: u16::try_from(state.owned_base_speed()).ok()?,
        }),
    };
    Some((
        facts,
        crate::gameplay_transport::soul_war_callbacks::source_third_taint_policy(
            states, runtime, issuer, target, now,
        )?,
    ))
}

/// Crystal 201189f combat.cpp:2337-2375 and tools.cpp:642-684: the area's
/// visibility origin is one tile from its center toward the actual caster.
pub fn area_sight_origin(
    caster: MovementLocalPosition,
    center: MovementLocalPosition,
) -> Option<MovementLocalPosition> {
    if caster.floor != center.floor {
        return None;
    }
    let dx = i64::from(caster.x) - i64::from(center.x);
    let dy = i64::from(caster.y) - i64::from(center.y);
    let (sx, sy) = match dx.abs().cmp(&dy.abs()) {
        std::cmp::Ordering::Greater => (dx.signum() as i32, 0),
        std::cmp::Ordering::Less => (0, dy.signum() as i32),
        std::cmp::Ordering::Equal => (dx.signum() as i32, dy.signum() as i32),
    };
    Some(MovementLocalPosition {
        x: center.x.checked_add(sx)?,
        y: center.y.checked_add(sy)?,
        floor: center.floor,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "same current physical read with an owner-sealed source stage"
)]
pub(super) async fn prepare_callback_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    plan: &oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast::CallbackStagePlan,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
) -> Option<CurrentTarget<'native>> {
    prepare_source_reader(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        SourceShape::Spell(plan.source()),
        plan.proposal(),
        parties,
        now,
        stamp,
        false,
        None,
        Some(plan),
    )
    .await
}
