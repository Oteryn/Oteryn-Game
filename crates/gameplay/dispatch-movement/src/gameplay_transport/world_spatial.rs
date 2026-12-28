//! `FIRST-CONTROL-WIRE-V1` typed payload codecs (#642 owner acceptance 5853424280).
//!
//! Moved to `oteryn-protocol-oteryn::world_spatial` (ADR-0011 §2, #162 A6, task
//! `OTV2-20260928-protocol-oteryn-crate-c1a`): a client also needs these codecs, and that crate
//! has no dependency on this one. This module re-exports the whole original `pub` surface
//! unchanged, so nothing else in this crate needed to change.

pub mod appearance_visibility;

use crate::movement::interest::{
    InterestChange, InterestDiff, InterestEntity, InterestIndex, VisibilityPosition,
    VisibilityQuery, VisibilitySettings, diff_interest,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::{
    ChannelEntities, ChannelEntity, VisibleKind,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, DELTA_TYPE_WORLD_SPATIAL_V1, SNAPSHOT_TYPE_WORLD_SPATIAL_V1, StepDirection,
    WorldSpatialError, WorldSpatialObservation, encode_world_spatial,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, ENTITY_IDENTITY_BYTES,
    EntityDetail, EntityFields, EntityKind, EntityLight, EntityLights, EntityRef,
    MAX_DELTA_ENTRIES, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, WorldSpatialEntitiesDelta,
    WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields, validate_delta, validate_snapshot,
};
use std::collections::BTreeMap;

/// WORLD-INTERACTION-0 §10.2 (`WORLDINT0-RL-20`): a shown entity's `light` changes on the wire
/// at most once in this many milliseconds.
pub const LIGHT_UPDATE_INTERVAL_MS: u64 = 1_000;

/// The lights of `entities` among `lights`, or none for a session without capability 19.
pub fn lights_of<'a>(
    entities: impl Iterator<Item = &'a WorldSpatialEntity>,
    fields: EntityFields,
    lights: &EntityLights,
) -> EntityLights {
    if !fields.light {
        return EntityLights::new();
    }
    entities
        .filter_map(|entity| {
            let identity = entity.entity.identity;
            lights.get(&identity).map(|light| (identity, *light))
        })
        .collect()
}

/// [`encode_visibility_snapshot_lit`] without lights.
#[cfg(any(test, feature = "test-support"))]
pub fn encode_visibility_snapshot(
    selected_capabilities: &[u32],
    snapshot: &WorldSpatialEntitiesSnapshot,
) -> Result<(u32, Vec<u8>), WorldSpatialError> {
    encode_visibility_snapshot_lit(selected_capabilities, snapshot, &EntityLights::new())
}

/// Server side: the payload type and bytes one session receives for a full snapshot. A session
/// that selected capability 6 gets the entity revision; every other session keeps the v1 type
/// with its own actor only. With capability 4 every object also carries the session's item
/// handle (ITEM-VIEW-1b, attached by `item_view::SessionItemView`). With capability 19 its lit
/// players and creatures carry the `lights` the session is shown ([`SessionVisibility::lights`]).
pub fn encode_visibility_snapshot_lit(
    selected_capabilities: &[u32],
    snapshot: &WorldSpatialEntitiesSnapshot,
    lights: &EntityLights,
) -> Result<(u32, Vec<u8>), WorldSpatialError> {
    if selected_capabilities.contains(&CAPABILITY_WORLD_SPATIAL_ENTITIES) {
        let fields = EntityFields::selected(selected_capabilities);
        let lights = lights_of(snapshot.entities.iter(), fields, lights);
        let payload =
            encode_world_spatial_entities_snapshot_with_fields(snapshot, fields, &lights)?;
        Ok((SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, payload))
    } else {
        validate_snapshot(snapshot)?;
        Ok((
            SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
            encode_world_spatial(&WorldSpatialObservation {
                content_generation: snapshot.content_generation,
                actor_position: snapshot.actor_position,
            }),
        ))
    }
}

/// [`encode_visibility_delta_lit`] without lights.
#[cfg(any(test, feature = "test-support"))]
pub fn encode_visibility_delta(
    selected_capabilities: &[u32],
    delta: &WorldSpatialEntitiesDelta,
) -> Result<(u32, Vec<u8>), WorldSpatialError> {
    encode_visibility_delta_lit(selected_capabilities, delta, &EntityLights::new())
}

/// Server side: the payload type and bytes one session receives for a delta, gated as above;
/// only the entered and updated entries carry their light.
pub fn encode_visibility_delta_lit(
    selected_capabilities: &[u32],
    delta: &WorldSpatialEntitiesDelta,
    lights: &EntityLights,
) -> Result<(u32, Vec<u8>), WorldSpatialError> {
    if selected_capabilities.contains(&CAPABILITY_WORLD_SPATIAL_ENTITIES) {
        let fields = EntityFields::selected(selected_capabilities);
        let lights = lights_of(delta.enter.iter().chain(&delta.update), fields, lights);
        let payload = encode_world_spatial_entities_delta_with_fields(delta, fields, &lights)?;
        Ok((DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, payload))
    } else {
        validate_delta(delta)?;
        Ok((
            DELTA_TYPE_WORLD_SPATIAL_V1,
            encode_world_spatial(&WorldSpatialObservation {
                content_generation: delta.content_generation,
                actor_position: delta.actor_position,
            }),
        ))
    }
}

/// Default direction until an actor has committed a movement or an explicit turn.
pub const PLACEHOLDER_ACTOR_DIRECTION: StepDirection = StepDirection::South;

/// VIS-3 known gap: the runtime carries no appearance yet.
pub const PLACEHOLDER_APPEARANCE_REF: u32 = 0;

/// VIS-3 known gap: the runtime keeps no maximum health beside the slot, so a live actor shows
/// full health.
pub const PLACEHOLDER_HEALTH_PERCENT: u8 = 100;

/// D85: an NPC entity always carries full health.
pub const NPC_HEALTH_PERCENT: u8 = 100;

/// `entity` as its observers keep it from its death until its corpse replaces it.
pub fn dead(mut entity: WorldSpatialEntity) -> WorldSpatialEntity {
    if let EntityDetail::Actor { health_percent, .. }
    | EntityDetail::ActorWithIcons { health_percent, .. } = &mut entity.detail
    {
        *health_percent = 0;
    }
    entity
}

pub fn wire_entity(entity: &ChannelEntity) -> WorldSpatialEntity {
    let actor = if !entity.source_icons.is_empty() {
        EntityDetail::ActorWithIcons {
            direction: entity.direction,
            appearance_ref: PLACEHOLDER_APPEARANCE_REF,
            health_percent: entity.health_percent,
            icons: entity.source_icons,
        }
    } else {
        EntityDetail::Actor {
            direction: entity.direction,
            appearance_ref: PLACEHOLDER_APPEARANCE_REF,
            health_percent: entity.health_percent,
        }
    };
    let (kind, detail) = match entity.kind {
        VisibleKind::Player => (EntityKind::Player, actor),
        VisibleKind::Creature | VisibleKind::PendingDeath => (EntityKind::Creature, actor),
        VisibleKind::Npc | VisibleKind::Hireling => (
            EntityKind::Npc,
            EntityDetail::Actor {
                direction: entity.direction,
                appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                health_percent: NPC_HEALTH_PERCENT,
            },
        ),
        // The handle is attached per session under capability 4 (`attach`).
        VisibleKind::Corpse {
            item_definition_ref,
            native_appearance_id,
        } => (
            EntityKind::Corpse,
            match native_appearance_id {
                Some(appearance_id) => EntityDetail::ObjectWithAppearance {
                    item_definition_ref: item_definition_ref.get(),
                    quantity: 1,
                    item_handle: None,
                    appearance_id,
                },
                None => EntityDetail::Object {
                    item_definition_ref: item_definition_ref.get(),
                    quantity: 1,
                    item_handle: None,
                },
            },
        ),
        VisibleKind::GroundItem {
            item_definition_ref,
        } => (
            EntityKind::GroundItem,
            EntityDetail::Object {
                item_definition_ref: item_definition_ref.get(),
                quantity: 1,
                item_handle: None,
            },
        ),
    };
    WorldSpatialEntity {
        motion: entity.motion,
        display_name: entity.display_name,
        kind,
        entity: EntityRef {
            identity: entity.identity,
            generation: entity.generation,
        },
        position: entity.position,
        detail,
    }
}

/// VIS-3: what one visibility refresh sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisibilityUpdate {
    /// Nothing the session sees changed.
    Unchanged,
    /// At most `MOVE-RL-08` changes.
    Delta(WorldSpatialEntitiesDelta),
    /// A larger change: the full current view (the resync disposition, MOVE-RL-11 §4.3).
    Snapshot(WorldSpatialEntitiesSnapshot),
}

/// VIS-3 (MOVE-RL-11 §4): the domain 1 view of one session with capability 6, composed from the
/// VIS-1 interest set of its Channel. The query keeps the own actor and then at most 255 others
/// in canonical order (the degrade disposition); each refresh is diffed against what the
/// session was last sent. It lives with the connection: a resumed connection starts from a new
/// snapshot.
///
/// MAP-ITEM-REF-1 (CP D885): objects are shown only to a session that selected capability 4;
/// without it an object's `item_definition_ref` names nothing the session can resolve, so the
/// default view drops every object before the interest query.
///
/// CLOCK-1 (WORLD-INTERACTION-0 §10.2): with capability 19 the view also shows each player's and
/// creature's `light`. A shown entity whose light changes is updated at most once per
/// [`LIGHT_UPDATE_INTERVAL_MS`]; until then it keeps the light last sent, even in an entry sent
/// for a move.
#[derive(Debug, Clone, Default)]
pub struct SessionVisibility {
    pub shown: Option<VisibilityQuery>,
    pub entities: BTreeMap<[u8; ENTITY_IDENTITY_BYTES], WorldSpatialEntity>,
    pub objects: bool,
    pub motion: bool,
    pub light: bool,
    /// The light last sent for each shown lit entity.
    pub lights: EntityLights,
    /// When each shown entity's light last changed on the wire, in owner milliseconds.
    pub light_sent_at: BTreeMap<[u8; ENTITY_IDENTITY_BYTES], u64>,
    /// The content generation and own position of the last view sent: the header a
    /// header-only sidecar delta must repeat, or the client refuses it.
    pub published: Option<([u8; 32], ActorPosition)>,
}

impl SessionVisibility {
    /// Only an actor incarnation actually sent in this session's view can be examined.
    pub fn shows(&self, entity: EntityRef) -> bool {
        self.entities.get(&entity.identity).is_some_and(|shown| {
            shown.entity == entity
                && matches!(
                    shown.kind,
                    EntityKind::Player | EntityKind::Creature | EntityKind::Npc
                )
        })
    }

    pub fn shows_creature(&self, entity: EntityRef) -> bool {
        self.entities
            .get(&entity.identity)
            .is_some_and(|shown| shown.entity == entity && shown.kind == EntityKind::Creature)
    }

    /// Whether this corpse has been sent in this session's spatial view.
    pub fn shows_corpse(&self, identity: [u8; ENTITY_IDENTITY_BYTES]) -> bool {
        self.entities
            .get(&identity)
            .is_some_and(|shown| shown.kind == EntityKind::Corpse)
    }

    /// The content generation and own position the session last sent; `None` before any view.
    pub fn published(&self) -> Option<([u8; 32], ActorPosition)> {
        self.published
    }

    /// Detect committed movement of actors already published to this viewer.
    pub fn has_actor_movement(&self, update: &VisibilityUpdate) -> bool {
        let VisibilityUpdate::Delta(delta) = update else {
            return false;
        };
        self.published
            .is_some_and(|(_, position)| position != delta.actor_position)
            || delta.leave.iter().any(|entity| self.shows(*entity))
            || delta.update.iter().any(|current| {
                self.shows(current.entity)
                    && self
                        .entities
                        .get(&current.entity.identity)
                        .is_some_and(|prior| prior.position != current.position)
            })
    }

    /// Reuse published names for exact incarnations and defer actors without a name.
    pub fn defer_unnamed_actors(&self, channel: &mut ChannelEntities) {
        channel.entities.retain_mut(|entity| {
            if matches!(
                entity.kind,
                VisibleKind::Corpse { .. }
                    | VisibleKind::GroundItem { .. }
                    | VisibleKind::PendingDeath
            ) {
                return true;
            }
            if entity.display_name.is_none() {
                entity.display_name = self
                    .entities
                    .get(&entity.identity)
                    .filter(|known| known.entity.generation == entity.generation)
                    .and_then(|known| known.display_name);
            }
            entity.display_name.is_some()
        });
    }

    /// A view that shows objects (corpses) when `objects`, the session's capability 4.
    pub fn with_objects(objects: bool) -> Self {
        Self {
            objects,
            ..Self::default()
        }
    }

    /// The same view that also shows lights when `light`, the session's capability 19.
    pub fn lit(self, light: bool) -> Self {
        Self { light, ..self }
    }

    pub fn with_motion(self, motion: bool) -> Self {
        Self { motion, ..self }
    }

    /// The light last sent for each shown lit entity, for the encoders.
    pub fn lights(&self) -> &EntityLights {
        &self.lights
    }

    /// The light `channel` gives the entity now, or `None` without capability 19.
    pub fn current_light(
        &self,
        channel: &ChannelEntities,
        identity: &[u8; ENTITY_IDENTITY_BYTES],
    ) -> Option<EntityLight> {
        self.light
            .then(|| channel.lights.get(identity).copied())
            .flatten()
            .filter(|light| light.level != 0)
    }

    /// Records `light` as sent for `identity` at `now`. Showing an entity unlit is a sent light
    /// too: its first shown time starts the interval, so a light it gains next waits its turn.
    pub fn send_light(
        &mut self,
        identity: [u8; ENTITY_IDENTITY_BYTES],
        light: Option<EntityLight>,
        now: u64,
    ) {
        if self.lights.get(&identity).copied() == light {
            self.light_sent_at.entry(identity).or_insert(now);
            return;
        }
        self.light_sent_at.insert(identity, now);
        match light {
            Some(light) => self.lights.insert(identity, light),
            None => self.lights.remove(&identity),
        };
    }

    /// Whether `identity`'s light may change on the wire at `now`.
    pub fn light_due(&self, identity: &[u8; ENTITY_IDENTITY_BYTES], now: u64) -> bool {
        self.light_sent_at
            .get(identity)
            .is_none_or(|sent| now.saturating_sub(*sent) >= LIGHT_UPDATE_INTERVAL_MS)
    }

    /// The full view's lights: every selected entity is shown its current light.
    pub fn show_lights(&mut self, channel: &ChannelEntities, selected: &[WorldSpatialEntity]) {
        for entity in selected {
            let identity = entity.entity.identity;
            let light = self.current_light(channel, &identity);
            self.send_light(identity, light, channel.observed_at_ms);
        }
        self.forget_lights(selected);
    }

    /// Drops the light state of entities no longer shown.
    pub fn forget_lights(&mut self, selected: &[WorldSpatialEntity]) {
        let shown: std::collections::BTreeSet<_> = selected
            .iter()
            .map(|entity| entity.entity.identity)
            .collect();
        self.lights.retain(|identity, _| shown.contains(identity));
        self.light_sent_at
            .retain(|identity, _| shown.contains(identity));
    }

    /// The query of `channel` from the observer, and each selected entity in its wire form, in
    /// the query's order (own actor first). `attach` gives each object its item handle under
    /// capability 4. An observer that is not in `channel`, or not on a valid floor, fails.
    pub fn select(
        &self,
        channel: &ChannelEntities,
        attach: &mut dyn FnMut(&mut [WorldSpatialEntity]) -> Result<(), WorldSpatialError>,
    ) -> Result<(VisibilityQuery, Vec<WorldSpatialEntity>), WorldSpatialError> {
        let mut index = InterestIndex::new();
        let mut by_identity = BTreeMap::new();
        for entity in &channel.entities {
            if entity.kind == VisibleKind::PendingDeath
                && (!self.objects
                    || !self.shows_creature(EntityRef {
                        identity: entity.identity,
                        generation: entity.generation,
                    }))
            {
                continue;
            }
            if !self.objects
                && matches!(
                    entity.kind,
                    VisibleKind::Corpse { .. } | VisibleKind::GroundItem { .. }
                )
            {
                continue;
            }
            // An entity off the -15..=15 floors cannot be shown; the observer then fails below.
            let Ok(position) = VisibilityPosition::new(
                entity.position.x,
                entity.position.y,
                entity.position.floor,
            ) else {
                continue;
            };
            index.upsert(InterestEntity {
                identity: entity.identity,
                position,
                revision: entity.revision,
            });
            by_identity.insert(entity.identity, entity);
        }
        let query = index
            .query(&channel.observer, VisibilitySettings::REFERENCE)
            .map_err(|_| WorldSpatialError::Malformed)?;
        let mut selected = query
            .entities()
            .iter()
            .map(|entity| {
                by_identity
                    .get(&entity.identity)
                    .and_then(|entry| {
                        if entry.kind == VisibleKind::PendingDeath {
                            self.entities.get(&entry.identity).copied().map(dead)
                        } else {
                            Some(wire_entity(entry))
                        }
                    })
                    .ok_or(WorldSpatialError::Malformed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if selected
            .first()
            .is_none_or(|own| own.kind != EntityKind::Player)
        {
            return Err(WorldSpatialError::Malformed);
        }
        if !self.motion {
            for entity in &mut selected {
                entity.motion = None;
            }
        }
        attach(&mut selected)?;
        Ok((query, selected))
    }

    pub fn snapshot_of(
        channel: &ChannelEntities,
        selected: &[WorldSpatialEntity],
    ) -> Result<WorldSpatialEntitiesSnapshot, WorldSpatialError> {
        let own = selected.first().ok_or(WorldSpatialError::Malformed)?;
        Ok(WorldSpatialEntitiesSnapshot {
            content_generation: channel.content_generation,
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: selected.to_vec(),
        })
    }

    pub fn show(
        &mut self,
        channel: &ChannelEntities,
        query: VisibilityQuery,
        selected: Vec<WorldSpatialEntity>,
    ) {
        self.published = selected
            .first()
            .map(|own| (channel.content_generation, own.position));
        self.shown = Some(query);
        self.entities = selected
            .into_iter()
            .map(|entity| (entity.entity.identity, entity))
            .collect();
    }

    /// The full current view, for the join, resync or resume snapshot.
    pub fn snapshot(
        &mut self,
        channel: &ChannelEntities,
        attach: &mut dyn FnMut(&mut [WorldSpatialEntity]) -> Result<(), WorldSpatialError>,
    ) -> Result<WorldSpatialEntitiesSnapshot, WorldSpatialError> {
        let (query, selected) = self.select(channel, attach)?;
        let snapshot = Self::snapshot_of(channel, &selected)?;
        self.show_lights(channel, &selected);
        self.show(channel, query, selected);
        Ok(snapshot)
    }

    /// What changed since the session was last sent its view: a delta of at most 256 entries, or
    /// a snapshot when the change is larger (or nothing was shown yet).
    pub fn refresh(
        &mut self,
        channel: &ChannelEntities,
        attach: &mut dyn FnMut(&mut [WorldSpatialEntity]) -> Result<(), WorldSpatialError>,
    ) -> Result<VisibilityUpdate, WorldSpatialError> {
        let (query, selected) = self.select(channel, attach)?;
        let Some(shown) = &self.shown else {
            let snapshot = Self::snapshot_of(channel, &selected)?;
            self.show_lights(channel, &selected);
            self.show(channel, query, selected);
            return Ok(VisibilityUpdate::Snapshot(snapshot));
        };
        let changes = match diff_interest(shown, &query) {
            InterestDiff::Resync(_) => {
                let snapshot = Self::snapshot_of(channel, &selected)?;
                self.show_lights(channel, &selected);
                self.show(channel, query, selected);
                return Ok(VisibilityUpdate::Snapshot(snapshot));
            }
            InterestDiff::Delta(changes) => changes,
        };
        let current: BTreeMap<_, _> = selected
            .iter()
            .map(|entity| (entity.entity.identity, *entity))
            .collect();
        let own = selected.first().ok_or(WorldSpatialError::Malformed)?;
        let mut delta = WorldSpatialEntitiesDelta {
            content_generation: channel.content_generation,
            actor_position: own.position,
            enter: Vec::new(),
            update: Vec::new(),
            leave: Vec::new(),
        };
        for change in &changes {
            match change {
                InterestChange::Enter(entity) => delta.enter.push(
                    *current
                        .get(&entity.identity)
                        .ok_or(WorldSpatialError::Malformed)?,
                ),
                InterestChange::Update(entity) => delta.update.push(
                    *current
                        .get(&entity.identity)
                        .ok_or(WorldSpatialError::Malformed)?,
                ),
                InterestChange::Leave(identity) => delta.leave.push(
                    self.entities
                        .get(identity)
                        .ok_or(WorldSpatialError::Malformed)?
                        .entity,
                ),
            }
        }
        // Actor metadata, corpse Item and display-name changes do not advance
        // a position revision. Publish them through the same selected record.
        for entity in &selected {
            let identity = entity.entity.identity;
            let Some(prior) = self.entities.get(&identity) else {
                continue;
            };
            let actor_changed = matches!(
                entity.detail,
                EntityDetail::Actor { .. } | EntityDetail::ActorWithIcons { .. }
            ) && prior.detail != entity.detail;
            let object_changed = matches!(
                entity.detail,
                EntityDetail::Object { .. } | EntityDetail::ObjectWithAppearance { .. }
            ) && prior.detail != entity.detail;
            if (actor_changed
                || object_changed
                || prior.display_name != entity.display_name
                || prior.motion != entity.motion)
                && !delta
                    .enter
                    .iter()
                    .chain(&delta.update)
                    .any(|shown| shown.entity.identity == identity)
            {
                if delta.enter.len() + delta.update.len() + delta.leave.len() == MAX_DELTA_ENTRIES {
                    let snapshot = Self::snapshot_of(channel, &selected)?;
                    self.show_lights(channel, &selected);
                    self.show(channel, query, selected);
                    return Ok(VisibilityUpdate::Snapshot(snapshot));
                }
                delta.update.push(*entity);
            }
        }
        // CLOCK-1: an entered entity shows its current light; a moved one its current light if
        // due, else the light last sent; any other shown entity whose light changed is updated
        // once due, within the delta ceiling (a deferred one follows on a later refresh).
        let now = channel.observed_at_ms;
        for entity in &delta.enter {
            let identity = entity.entity.identity;
            self.light_sent_at.remove(&identity);
            self.lights.remove(&identity);
            let light = self.current_light(channel, &identity);
            self.send_light(identity, light, now);
        }
        for entity in &delta.update {
            let identity = entity.entity.identity;
            if self.light_due(&identity, now) {
                let light = self.current_light(channel, &identity);
                self.send_light(identity, light, now);
            }
        }
        let mut room = MAX_DELTA_ENTRIES
            .saturating_sub(delta.enter.len() + delta.update.len() + delta.leave.len());
        for entity in &selected {
            let identity = entity.entity.identity;
            let light = self.current_light(channel, &identity);
            if room == 0
                || !self.entities.contains_key(&identity)
                || delta
                    .update
                    .iter()
                    .any(|shown| shown.entity.identity == identity)
                || self.lights.get(&identity).copied() == light
                || !self.light_due(&identity, now)
            {
                continue;
            }
            delta.update.push(*entity);
            self.send_light(identity, light, now);
            room -= 1;
        }
        self.forget_lights(&selected);
        self.show(channel, query, selected);
        if delta.enter.is_empty() && delta.update.is_empty() && delta.leave.is_empty() {
            Ok(VisibilityUpdate::Unchanged)
        } else {
            Ok(VisibilityUpdate::Delta(delta))
        }
    }
}

/// STEP-PACE-WIRE-1 rollout switch, the environment variable of the `serve` process. Capability 13
/// clients built before STEP-PACE-WIRE-0 (#2034) refuse field 2, so the server writes no receipt
/// until the operator sets it to exactly `1`, after the updated capability 13 decoder client is
/// released. Unset or any other value: off, every step result keeps its former bytes.
pub const STEP_WAIT_RECEIPTS_ENV: &str = "OTERYN_STEP_WAIT_RECEIPTS";

/// Whether the switch value turns the receipt on: only exactly `1` does.
pub fn step_wait_receipts_switch(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// The process-wide [`STEP_WAIT_RECEIPTS_ENV`] switch, read once and fixed for the process.
pub fn step_wait_receipts_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        step_wait_receipts_switch(std::env::var_os(STEP_WAIT_RECEIPTS_ENV).as_deref())
    })
}

/// STEP-PACE-WIRE-1: the `MOVED` receipt, the exact step duration the pacing clock recorded, in
/// milliseconds; 0 (no receipt) without a duration or for one that is not a whole number of
/// milliseconds within `u32`.
pub fn moved_step_wait_ms(duration: Option<std::time::Duration>) -> u32 {
    duration
        .filter(|duration| duration.subsec_nanos() % 1_000_000 == 0)
        .and_then(|duration| u32::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

/// STEP-PACE-WIRE-1: the `TOO_EARLY` receipt, the time `left` until the pacing clock is due,
/// rounded up to whole milliseconds (saturating); 0 (no receipt) when no deadline runs.
pub fn too_early_step_wait_ms(left: Option<std::time::Duration>) -> u32 {
    left.map_or(0, |left| {
        let millis = left.as_nanos().div_ceil(1_000_000);
        u32::try_from(millis).unwrap_or(u32::MAX)
    })
}
