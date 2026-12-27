//! Crystal201189f data-global/scripts/quests/a_piece_of_cake/actions_cake_bite.lua:5-63
//! and data-global/scripts/lib/a_piece_of_cake_config.lua:127-185,508-512:
//! normal fixed-map USE and the existing terrain projection.
use super::world_map::{MapTargetRefusal, MapViewSource, resolve_map_target};
use super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
};
use crate::durability::cake_event::{CakeBite, CakeMapSource};
use crate::durability::item_decay_retire::CorpseDecayFence;
use crate::durability::raid_runner::cake::CAKE_ACTIONS;
use crate::durability::terrain_tool::{MapMutation, TerrainScope};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, RuntimeScopeRefV1};
use crate::map::WorldBase;
use crate::map::facts::cake_bridge;
use crate::map::overlay::TilePos;
use crate::map::view::{self, ComposedEntry, EntrySource, MapEntryKey, MapFacts};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_world_bundle::bundle::TerrainKind;

fn bridge_item(pos: TilePos) -> Option<u16> {
    let c = &*CAKE;
    if pos.floor != cake_bridge::FLOOR || !(cake_bridge::Y[0]..=cake_bridge::Y[1]).contains(&pos.y)
    {
        return None;
    }
    if (c.bridge_x[0]..=c.bridge_x[1]).contains(&pos.x) {
        Some(cake_bridge::GROUND)
    } else {
        cake_bridge::EDGES
            .contains(&pos.x)
            .then_some(cake_bridge::EDGE_ITEM)
    }
}

pub(super) fn has_projected_bridge_floor(
    base: &WorldBase,
    facts: &impl MapFacts,
    pos: TilePos,
    entries: &[ComposedEntry],
) -> bool {
    if bridge_item(pos) != Some(cake_bridge::GROUND) {
        return false;
    }
    let Some(original) = base.tile(pos.x, pos.y, pos.floor) else {
        return false;
    };
    // The durable projection replaces a base placement in this Channel's facts.
    // A restored or authored floor, and added items with this appearance, are
    // not evidence of an active bridge.
    entries.iter().any(|entry| {
        let EntrySource::Base {
            ordinal,
            placement_key,
            ..
        } = entry.source
        else {
            return false;
        };
        entry.facts.appearance_id == cake_bridge::GROUND
            && entry.facts.terrain_kind == Some(TerrainKind::Ground)
            && matches!(entry.facts.definition, MapDefinition::Item(_))
            && original.appearance(ordinal) != Some(cake_bridge::GROUND)
            && facts.object_revision(placement_key) != 0
    })
}

fn hex(bytes: impl IntoIterator<Item = u8>) -> String {
    bytes.into_iter().map(|b| format!("{b:02x}")).collect()
}
fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}
fn item_id(key: &str) -> Option<u16> {
    key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()
}
type CachedCakeMapSources = ([u8; 32], [u8; 32], Vec<CakeMapSource>);

#[derive(Default)]
pub(super) struct SourceCache(std::sync::Mutex<Option<CachedCakeMapSources>>);

pub(super) const SEASON_REGENERATION_KEY: &str = "world.season.regeneration";
pub(super) const SEASON_REGENERATION_SUB_ID: u32 = 615;
pub(super) const CAKE_REGENERATION_KEY: &str = "world.cake.regeneration";

/// Shared by the Channel and its House residents. Periodic actor ticks only read it.
#[derive(Default)]
pub(super) struct BonusCache(
    std::sync::Mutex<Option<BonusSample>>,
    std::sync::Mutex<Option<(std::time::Instant, u32)>>,
);

struct BonusSample {
    checked_at: std::time::Instant,
    expires_at: Option<std::time::Instant>,
}

impl BonusCache {
    fn publish(
        &self,
        checked_at: std::time::Instant,
        bonus: Option<crate::durability::cake_event::CakeWorldBonus>,
    ) {
        if let Ok(mut cache) = self.0.lock()
            && cache
                .as_ref()
                .is_none_or(|sample| sample.checked_at <= checked_at)
        {
            *cache = Some(BonusSample {
                checked_at,
                expires_at: bonus.and_then(|bonus| {
                    checked_at.checked_add(std::time::Duration::from_millis(bonus.remaining_ms))
                }),
            });
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn cake_regeneration_deadline(&self) -> Option<std::time::Instant> {
        self.states.cake_bonus.0.lock().ok()?.as_ref()?.expires_at
    }

    pub(super) fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)> {
        *self.states.cake_bonus.1.lock().ok()?
    }

    pub(in crate::gameplay_transport) async fn refresh_cake_regeneration(
        &self,
    ) -> Result<(), crate::durability::DurabilityError> {
        use std::time::{Duration, Instant};
        const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
        let checked_at = Instant::now();
        if let Ok(mut cache) = self.states.cake_bonus.0.lock() {
            if cache.as_ref().is_some_and(|sample| {
                checked_at.saturating_duration_since(sample.checked_at) < REFRESH_INTERVAL
            }) {
                return Ok(());
            }
            let expires_at = cache.as_ref().and_then(|sample| sample.expires_at);
            *cache = Some(BonusSample {
                checked_at,
                expires_at,
            });
        }
        let bonus = self.root.cake_world_bonus(self.world_id).await;
        if let Ok(seasonal) = self.root.seasonal_regeneration(self.world_id).await
            && let Ok(mut cache) = self.states.cake_bonus.1.lock()
        {
            *cache = seasonal.and_then(|(remaining, percent)| {
                checked_at
                    .checked_add(Duration::from_millis(remaining))
                    .map(|deadline| (deadline, percent))
            });
        }
        self.states.cake_bonus.publish(checked_at, bonus?);
        Ok(())
    }
}

pub(super) fn tick_house_regeneration(
    state: &mut crate::spell::cast::PlayerSpellState,
    deadline: Option<std::time::Instant>,
    now_us: u64,
    content_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
) {
    if let Some(deadline) = deadline {
        let _ = apply_world_cake_regeneration(state, deadline, now_us, content_digest, session);
    }
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    if state
        .owned_conditions()
        .get(ConflictKey::Recovery)
        .is_some_and(|effect| effect.definition().key() == CAKE_REGENERATION_KEY)
    {
        let _ = crate::spell::actor_conditions::tick_spell_regeneration(
            state,
            now_us,
            CAKE_REGENERATION_KEY,
        );
    }
}

pub(super) fn apply_world_cake_regeneration(
    state: &mut crate::spell::cast::PlayerSpellState,
    deadline: std::time::Instant,
    now_us: u64,
    content_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
) -> Option<()> {
    apply_world_regeneration(state, deadline, now_us, content_digest, session, None)
}

pub(super) fn apply_world_regeneration(
    state: &mut crate::spell::cast::PlayerSpellState,
    deadline: std::time::Instant,
    now_us: u64,
    content_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
    seasonal_percent: Option<u32>,
) -> Option<()> {
    use crate::spell::Vocation;
    use oteryn_gameplay_domain::domain::condition::{ConditionValues, ConflictKey};
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    // The native condition tick samples time in whole milliseconds.
    let now_us = now_us / 1_000 * 1_000;
    let (key, conflict, sub_id) = if seasonal_percent.is_some() {
        (
            SEASON_REGENERATION_KEY,
            ConflictKey::SpellRegeneration(SEASON_REGENERATION_SUB_ID),
            SEASON_REGENERATION_SUB_ID,
        )
    } else {
        (CAKE_REGENERATION_KEY, ConflictKey::Recovery, 0)
    };
    let before = state.owned_conditions();
    if state.vitals().health == 0
        || before
            .active_at(conflict, now_us)
            .is_some_and(|condition| condition.definition().key() == key)
    {
        return Some(());
    }
    let remaining_ms = u32::try_from(
        deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis(),
    )
    .ok()
    .filter(|remaining| *remaining > 0)?;
    // Crystal world_bonus.lua:26-48 adds a separate COMBAT/sub0 regeneration
    // condition. Nonzero vocation gains yield at least one additional point.
    let vocation = state.source_party_vocation();
    let rate = crate::spell::food_regeneration::rate(vocation);
    // Crystal data/XML/vocations.xml:139,151 supplies the Cake condition's Monk intervals.
    let health_interval_ms = match (seasonal_percent, vocation) {
        (None, Vocation::Monk) => CAKE.monk_ms,
        (None, Vocation::ExaltedMonk) => CAKE.exalted_monk_ms,
        _ => rate.health_period_ms,
    };
    let extra = |gain: u32, interval: u32| {
        if let Some(percent) = seasonal_percent.filter(|percent| *percent > 0) {
            (gain, interval.saturating_mul(100).div_ceil(percent))
        } else {
            (
                if gain == 0 {
                    0
                } else {
                    (gain / CAKE.gain_divisor).max(1)
                },
                interval,
            )
        }
    };
    let (health_gain, health_interval_ms) = extra(rate.health_amount, health_interval_ms);
    let (mana_gain, mana_interval_ms) = extra(rate.mana_amount, rate.mana_period_ms);
    let definition = ConditionDefinition::new(
        key,
        1,
        ConditionValues::SpellRegeneration {
            sub_id,
            duration_ms: remaining_ms,
            health_gain,
            health_interval_ms,
            mana_gain,
            mana_interval_ms,
        },
    )?;
    let root = GameplayDecisionRoot::from_bytes(content_digest);
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(state.owned_base_speed()).ok()?,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(*session.as_bytes()),
    };
    let mut next = before.clone();
    next.apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
        .ok()?;
    let revision = state.revision().checked_add(1)?;
    let expected = state.owned_conditions().clone();
    state.apply_batch_conditions(&expected, &next).ok()?;
    state.source_set_batch_revision(revision);
    Some(())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn immutable_cake_candidate(&self, target: &WorldObjectTarget) -> bool {
        let Some(map) = self.bundle_map() else {
            return false;
        };
        if target.placement.len() != 40 || target.placement[..32] != map.overlay.base().digest() {
            return false;
        }
        let Ok(bytes) = target.placement[32..].try_into() else {
            return false;
        };
        let key = u64::from_be_bytes(bytes);
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        let facts = map.facts.base_only();
        let Some(tile) = view::compose_tile(&map.overlay, &facts, pos).ok().flatten() else {
            return false;
        };
        let Some(entry) = tile
            .entries
            .into_iter()
            .find(|entry| entry.source.key() == MapEntryKey::Base(key))
        else {
            return false;
        };
        let MapDefinition::Item(reference) = entry.facts.definition else {
            return false;
        };
        let Some(index) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.item_index())
        else {
            return false;
        };
        super::item_look::typed_definition(index, reference)
            .and_then(|definition| item_id(&definition.production_key))
            .is_some_and(|id| CAKE_ACTIONS.bite.contains(&id))
    }

    /// Immutable source facts, never the current hidden/transformed stack, define
    /// the tower's fixed placements (config.lua127-134,162-185,508-512).
    fn cake_sources(&self) -> Option<Vec<CakeMapSource>> {
        let map = self.bundle_map()?;
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let bundle = map.overlay.base().digest();
        let facts = map.facts.base_only();
        let mut cache = self.states.cake_sources.0.lock().ok()?;
        if let Some((cached_bundle, cached_content, entries)) = cache.as_ref()
            && *cached_bundle == bundle
            && *cached_content == native.source_digest()
        {
            return Some(entries.clone());
        }
        let compact = CAKE_ACTIONS
            .bite
            .into_iter()
            .chain(CAKE.upper)
            .filter_map(|id| {
                index
                    .definition_ref("Item", &format!("oteryn:item.tibia.i{id}"), "definition-r1")
                    .map(|reference| reference.get() - 1)
            })
            .collect::<std::collections::BTreeSet<_>>();
        let mut sources = Vec::new();
        // Derived geometry cache only: normal bundle palettes and native Item
        // identities remain the sole registry. Edible USE is globally registered;
        // only upper-floor removal is restricted to the donor tower rectangle.
        for (floor, x, y, raw) in map.overlay.base().tiles() {
            let pos = TilePos { x, y, floor };
            let bridge_item = bridge_item(pos).unwrap_or_default();
            if bridge_item == 0 && !raw.ids().iter().any(|id| compact.contains(id)) {
                continue;
            }
            let Ok(z) = u8::try_from(-i16::from(floor)) else {
                continue;
            };
            let Some(tile) = view::compose_tile(&map.overlay, &facts, pos).ok()? else {
                continue;
            };
            for entry in tile.entries {
                let MapEntryKey::Base(key) = entry.source.key() else {
                    continue;
                };
                if entry.facts.bound
                    || entry.facts.count != 1
                    || entry.facts.sub_type != 0
                    || map.facts.terrain_tool_action(key) != Some(None)
                {
                    continue;
                }
                let id = match entry.facts.definition {
                    MapDefinition::Item(reference) => item_id(
                        &super::item_look::typed_definition(index, reference)?.production_key,
                    )?,
                    MapDefinition::Terrain(_) if bridge_item != 0 => 0,
                    _ => continue,
                };
                let upper = (CAKE.tower_z[0]..=CAKE.tower_z[1]).contains(&z)
                    && (CAKE.tower_x[0]..=CAKE.tower_x[1]).contains(&x)
                    && (CAKE.tower_y[0]..=CAKE.tower_y[1]).contains(&y)
                    && CAKE.upper.contains(&id);
                if bridge_item == 0
                    && !((z == CAKE.edible_z && CAKE_ACTIONS.bite.contains(&id)) || upper)
                {
                    continue;
                }
                sources.push(CakeMapSource {
                    placement: hex(bundle.into_iter().chain(key.to_be_bytes())),
                    spatial: hex(key.to_be_bytes()),
                    source_item: id,
                    bridge_item,
                    x,
                    y,
                    z,
                });
                if sources.len() > 8192 {
                    return None;
                }
            }
        }
        *cache = Some((bundle, native.source_digest(), sources.clone()));
        Some(sources)
    }
    pub(in crate::gameplay_transport) async fn refresh_cake_world_map(&self) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return false;
        };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let fence = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().runtime_scope()
                != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
            {
                return false;
            }
            let Ok(owner) = runtime.owner_fence() else {
                return false;
            };
            CorpseDecayFence {
                runtime_scope: runtime.binding().runtime_scope(),
                scope_ownership_generation: owner.generation(),
            }
        };
        let scope = TerrainScope {
            map_revision: crate::map::overlay::map_revision(map.overlay.base()),
            content_generation: native.source_digest(),
            reset_epoch: match i64::try_from(self.reset_epoch) {
                Ok(epoch) => epoch,
                Err(_) => return false,
            },
        };
        let Some(sources) = self.cake_sources() else {
            return false;
        };
        let projection = match self
            .root
            .project_world_cake(
                self.holder,
                fence,
                map.overlay.base().digest(),
                scope,
                sources,
            )
            .await
        {
            Ok(projection) => projection,
            Err(error) => {
                super::flag_checkout(error);
                return false;
            }
        };
        let runtime = self.runtime.lock().await;
        if !runtime
            .owner_fence()
            .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
            || super::item_ref_admission::pinned_index(&runtime, self.active_generation).is_none()
        {
            return false;
        }
        let base = map.facts.base_only();
        for row in projection.states {
            let Ok(bytes) = row.placement.get(32..).unwrap_or_default().try_into() else {
                return false;
            };
            let key = u64::from_be_bytes(bytes);
            let Some((pos, _)) = view::placement_of(key) else {
                return false;
            };
            let Some(tile) = view::compose_tile(&map.overlay, &base, pos).ok().flatten() else {
                return false;
            };
            let Some(entry) = tile
                .entries
                .into_iter()
                .find(|entry| entry.source.key() == MapEntryKey::Base(key))
            else {
                return false;
            };
            let Ok(revision) = u64::try_from(row.revision) else {
                return false;
            };
            let bridge = bridge_item(pos);
            let after = if bridge.is_some() && projection.restore {
                Some(entry.facts)
            } else if bridge.is_some_and(|item| u32::from(item) == row.item) {
                let Some(reference) = native.item_index().and_then(|index| {
                    index.definition_ref(
                        "Item",
                        &format!("oteryn:item.tibia.i{}", row.item),
                        "definition-r1",
                    )
                }) else {
                    return false;
                };
                Some(view::EntryFacts {
                    definition: MapDefinition::Item(reference),
                    appearance_id: row.item as u16,
                    terrain_kind: Some(TerrainKind::Ground),
                    blocks_projectile: false,
                    pickupable: false,
                    ..entry.facts
                })
            } else {
                (row.item != 0).then_some(entry.facts)
            };
            if !(if bridge.is_some() {
                map.facts
                    .install_cake_bridge_state(key, revision, entry.facts, after)
            } else {
                map.facts
                    .install_gathering_state(key, revision, entry.facts, after)
            }) {
                return false;
            }
        }
        true
    }
    pub(in crate::gameplay_transport) async fn use_cake_world_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let fence = command.item_fence?;
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return None;
        }
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let command_type = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
        let intent = match super::connection::original_wire(reference, command_type) {
            Some(wire) => wire,
            None => oteryn_protocol_oteryn::world_object::encode_use_intent(target).ok()?,
        };
        let map = self.bundle_map()?;
        // An authored door can never have a cake bite receipt for this exact placement.
        // Leave its USE to the door owner even when the cake receipt store is unavailable.
        if target
            .placement
            .strip_prefix(map.overlay.base().digest().as_slice())
            .and_then(|key| <[u8; 8]>::try_from(key).ok())
            .is_some_and(|key| map.facts.doors().contains(u64::from_be_bytes(key)))
        {
            return None;
        }
        let native = self.active_generation?.native_gameplay()?;
        let candidate = self.immutable_cake_candidate(target);
        if !candidate {
            // The route has looked for the receipt of this command already, cake bites included.
            if super::connection::probed(reference) {
                return None;
            }
            let budget = super::AdmissionRetryBudget::for_command(self.root);
            let has_receipt = match self
                .root
                .world_cake_receipt_exists(reference, budget.deadline)
                .await
            {
                Ok(exists) => exists,
                Err(error) => {
                    super::command_write::record_prewrite_read_error(&error);
                    return Some(outcome(UseDisposition::Rejected));
                }
            };
            if !has_receipt {
                return None;
            }
        }
        match self
            .probe_owner_receipt(reference, command_type, &intent, fence)
            .await
        {
            Ok(Some(crate::durability::command_replay::CommandReceipt::Stale)) => {
                return Some(outcome(UseDisposition::StaleState));
            }
            Ok(Some(_)) => return Some(outcome(UseDisposition::Committed)),
            Ok(None) => {}
            Err(_) => {
                // A stale non-cake target can be refused from current map truth.
                // Neither a cake replay nor a new USE can commit for that target.
                if !candidate {
                    let generation = self
                        .runtime
                        .lock()
                        .await
                        .content_pin()
                        .client_artifact_digest();
                    let facts = map.facts.pinned();
                    let source = MapViewSource {
                        overlay: &map.overlay,
                        facts: &facts,
                        content_generation: generation,
                        reset_epoch: self.reset_epoch,
                    };
                    if matches!(
                        resolve_map_target(&source, target, |_| None::<()>),
                        Err(MapTargetRefusal::Use(UseDisposition::StaleState))
                    ) {
                        return Some(outcome(UseDisposition::StaleState));
                    }
                }
                return Some(outcome(UseDisposition::Rejected));
            }
        }
        if !candidate {
            return None;
        }
        let Ok(permit) = self.spell_lane_permit().await else {
            return Some(outcome(UseDisposition::Exhausted));
        };
        let (at, generation) = {
            let runtime = self.runtime.lock().await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return Some(outcome(UseDisposition::StaleState));
            }
            (
                runtime.read_actor_position(actor).ok()?.position(),
                runtime.content_pin().client_artifact_digest(),
            )
        };
        if !self.refresh_cake_world_map().await {
            return Some(outcome(UseDisposition::NotPossible));
        }
        let facts = map.facts.pinned();
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation: generation,
            reset_epoch: self.reset_epoch,
        };
        let resolved = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let entry = view::compose_tile(&map.overlay, &facts, resolved.pos)
            .ok()??
            .entries
            .into_iter()
            .find(|entry| entry.source.key() == MapEntryKey::Base(resolved.placement_key))?;
        let MapDefinition::Item(reference) = entry.facts.definition else {
            return None;
        };
        let definition = super::item_look::typed_definition(native.item_index()?, reference)?;
        let id = item_id(&definition.production_key)?;
        if !CAKE_ACTIONS.bite.contains(&id) {
            return None;
        }
        if i32::from(resolved.pos.floor) != -i32::from(at.floor)
            || i32::from(resolved.pos.x).abs_diff(at.x) > 1
            || i32::from(resolved.pos.y).abs_diff(at.y) > 1
        {
            return Some(outcome(UseDisposition::TooFar));
        }
        let expected_revision = match i64::try_from(target.expected_revision) {
            Ok(revision) => revision,
            Err(_) => return Some(outcome(UseDisposition::StaleState)),
        };
        let request = CakeBite {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).ok()?,
            ),
            intent,
            scope: TerrainScope {
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_generation: native.source_digest(),
                reset_epoch: i64::try_from(self.reset_epoch).ok()?,
            },
            mutation: MapMutation {
                placement: target.placement.clone(),
                expected_revision,
                before: u32::from(id),
                after: 0,
                decay: Vec::new(),
            },
            floor: u8::try_from(-resolved.pos.floor).ok()?,
        };
        {
            let runtime = self.runtime.lock().await;
            if !runtime
                .read_actor_position(actor)
                .is_ok_and(|current| current.position() == at)
                || runtime.content_pin().client_artifact_digest() != generation
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || self
                    .states
                    .spell_states
                    .try_lock()
                    .map_or(true, |states| states.is_dead(actor))
            {
                return Some(outcome(UseDisposition::StaleState));
            }
            if !self
                .states
                .world_gate
                .lock()
                .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
            {
                return Some(outcome(UseDisposition::Exhausted));
            }
        }
        let checked_at = std::time::Instant::now();
        let disposition = match self
            .root
            .bite_world_cake(&permit, self.character, self.holder, fence, request)
            .await
        {
            Ok((disposition, Some(bonus))) => {
                self.states.cake_bonus.publish(checked_at, Some(bonus));
                disposition
            }
            Ok((disposition, None)) => disposition,
            Err(error) => {
                // A bite the busy database refused is repeated under the same command.
                super::flag_checkout(error);
                UseDisposition::NotPossible
            }
        };
        if disposition == UseDisposition::Committed {
            let _ = super::without_command_parking(self.refresh_cake_world_map()).await;
        }
        Some(outcome(disposition))
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn cake_errand_step(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        snapshot: crate::foundation::MovementPositionSnapshot,
    ) {
        let Some(map) = self.bundle_map() else { return };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        let Some(index) = native.item_index() else {
            return;
        };
        let p = snapshot.position();
        let Ok(x) = u16::try_from(p.x) else { return };
        let Ok(y) = u16::try_from(p.y) else { return };
        let Ok(floor) = i8::try_from(-p.floor) else {
            return;
        };
        let Some(tile) = view::compose_tile(&map.overlay, &map.facts, TilePos { x, y, floor })
            .ok()
            .flatten()
        else {
            return;
        };
        let source = tile.entries.iter().find_map(|entry| {
            let MapDefinition::Item(reference) = entry.facts.definition else {
                return None;
            };
            let id =
                item_id(&super::item_look::typed_definition(index, reference)?.production_key)?;
            if id == CAKE_ACTIONS.machine {
                let expected = CAKE_ACTIONS
                    .errands
                    .iter()
                    .find_map(|&(x, ys, z, action)| {
                        (i32::from(x) == p.x
                            && ys.map(i32::from).contains(&p.y)
                            && i16::try_from(z).ok() == Some(p.floor))
                        .then_some(action)
                    })?;
                let MapEntryKey::Base(key) = entry.source.key() else {
                    return None;
                };
                if map.facts.action_at(key) != Some(expected) {
                    return None;
                }
                return Some(id);
            }
            (CAKE_ACTIONS.isle[0]..=CAKE_ACTIONS.isle[1])
                .contains(&id)
                .then_some(id)
        });
        let Some(source) = source else { return };
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return;
        };
        {
            let runtime = self.runtime.lock().await;
            if runtime.read_actor_position(actor) != Ok(snapshot)
                || !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                return;
            }
        }
        let Some(_writing) = self.states.server_item_write(
            session,
            super::owner_copy::Part::Worn,
            super::channel_journal::Unsaved::RefuseAny,
        ) else {
            // The step stays at this phase and is tried again after the save.
            super::flag_busy(super::HolderBusy::deadline());
            return;
        };
        if let Err(error) = self
            .root
            .record_cake_errand_step(
                permit,
                self.character,
                self.holder,
                fence,
                actor.placement_identity(),
                snapshot.revision(),
                self.reset_epoch,
                p,
                source,
            )
            .await
        {
            // As above: the step stays at this phase and is tried again.
            super::flag_checkout(error);
            super::operator_event("cake_errand_step_transaction_failed");
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CakeContent {
    monk_ms: u32,
    exalted_monk_ms: u32,
    gain_divisor: u32,
    golem: &'static str,
    name: &'static str,
    line: &'static str,

    bridge_x: [u16; 2],
    upper: [u16; 6],
    tower_z: [u8; 2],
    tower_x: [u16; 2],
    tower_y: [u16; 2],
    edible_z: u8,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CAKE: std::sync::LazyLock<CakeContent> = std::sync::LazyLock::new(|| {
    let content: CakeContent = serde_json::from_str(include_str!(
        "../../../../../content/quests/cake-event.json"
    ))
    .expect("invalid quests/cake-event content");
    assert!(content.gain_divisor > 0);
    assert!(
        content.tower_x[0] <= content.tower_x[1]
            && content.tower_y[0] <= content.tower_y[1]
            && content.tower_z[0] <= content.tower_z[1]
            && content.bridge_x[0] <= content.bridge_x[1]
            && cake_bridge::Y[0] <= cake_bridge::Y[1]
            && CAKE_ACTIONS.isle[0] <= CAKE_ACTIONS.isle[1]
    );
    content
});

#[test]
fn load_cake_content() {
    std::sync::LazyLock::force(&CAKE);
    assert!(!CAKE_ACTIONS.errands.is_empty());
}

pub(super) fn extraction_speech() -> (&'static str, &'static str, &'static str) {
    (CAKE.golem, CAKE.name, CAKE.line)
}
