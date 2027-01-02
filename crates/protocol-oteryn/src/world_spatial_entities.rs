//! `MOVE-RL-11-VISIBILITY-V1` (VIS-2) typed payloads: the second schema revision of state domain 1
//! `WORLD_SPATIAL_VISIBILITY` (snapshot type 2, delta type 2), gated by the optional capability
//! 6 `WORLD_SPATIAL_ENTITIES`. Schema: `docs/contracts/protocol-oteryn/v1/world_spatial_v1.proto`.
//!
//! A session that did not select the capability keeps receiving the v1 types with its own actor
//! only (`world_spatial`). Decoding is strict: zero or unknown enum values, unknown, repeated or
//! kind-inconsistent fields, duplicate identities and over-bound payloads fail closed.
//!
//! ITEM-MOVE-WIRE-0 §4.1 (D212) adds field 10, the item handle of a corpse or ground item. It is
//! encoded and required only for a session that selected capability 4 `ITEM_VIEW_MOVE_V1` (the
//! `_with_item_handles` codecs); every other session receives the entry unchanged, without it.
//!
//! WORLD-INTERACTION-0 §10.2 (CLOCK-1) adds fields 11-12, the VIS-2 `light` of a player or
//! creature. Only a session that selected capability 19 `WORLD_LIGHT_V1` gets them, through the
//! `_with_fields` codecs. They are carried beside the entries as [`EntityLights`], so an entry
//! built without them is unchanged.

mod native_icons;
pub use native_icons::{
    CAPABILITY_CREATURE_HEALTH_HIDDEN_V1, CAPABILITY_NATIVE_CREATURE_ICONS_V1, NativeCreatureIcon,
    NativeCreatureIcons,
};
mod soulpit_icons;
pub use soulpit_icons::SoulpitCreatureIcon;

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU16, NonZeroU64};

pub const CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1: u32 = 386;

use crate::item_view::{CAPABILITY_ITEM_VIEW_MOVE_V1, ItemHandle};
use crate::world_clock::CAPABILITY_WORLD_LIGHT_V1;

use crate::world_spatial::{
    ActorPosition, CONTENT_GENERATION_BYTES, StepDirection, WorldSpatialError,
    WorldSpatialObservation, decode_position, decode_world_spatial, encode_position, push_tag,
    push_varint, read_bytes, read_varint,
};

pub const CAPABILITY_WORLD_SPATIAL_ENTITIES: u32 = 6;
pub const DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2: u32 = 2;
pub const SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2: u32 = 2;

/// `MOVE-RL-11` (D87): entities in one snapshot, own actor included.
pub const MAX_SNAPSHOT_ENTITIES: usize = 256;
/// `MOVE-RL-08`: enter, update and leave entries in one delta; a larger change is a snapshot.
pub const MAX_DELTA_ENTRIES: usize = 256;
/// Decision 4.4: bytes of one encoded entity entry.
pub const MAX_ENTITY_ENTRY_BYTES: usize = 128;
/// Decision 4.4: 256 x 128 B + 1,024 B header, for both the snapshot and the delta.
pub const MAX_WORLD_SPATIAL_ENTITIES_PAYLOAD_BYTES: usize = 33_792;
pub const ENTITY_IDENTITY_BYTES: usize = 16;
const MAX_HEALTH_PERCENT: u8 = 100;
/// Bytes of the health-hidden mark (field 17) of one entry: a two-byte tag and its one.
const MAX_HEALTH_HIDDEN_BYTES: usize = 3;
/// `WORLDINT0-RL-20`: bytes of the `light` fields 11-12 of one entry (two tagged 2-byte varints).
pub const MAX_ENTITY_LIGHT_BYTES: usize = 6;

/// VIS-2 `light` (WORLD-INTERACTION-0 §11.4): the light a player or creature gives off. A level of
/// 0 is no light.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntityLight {
    pub level: u8,
    pub color: u8,
}

/// The light of each lit player or creature in one payload, keyed by identity. Under capability
/// 19 an actor with no entry here gives off no light. A key that names no lit entry of the
/// payload, or a level of 0, fails closed on encode.
pub type EntityLights = BTreeMap<[u8; ENTITY_IDENTITY_BYTES], EntityLight>;

/// The optional entry fields a session's negotiation selected: field 10 under capability 4 and
/// fields 11-12 under capability 19. `inventory_capacity` admits the capacity-only delta (field
/// 7) of capability 508 and `guild_emblems` the emblems-only delta (field 8) of capability 509.
/// `health_hidden` admits field 17 and the boss shield icon of capability 803.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntityFields {
    pub actor_motion: bool,
    pub display_names: bool,
    pub guild_emblems: bool,
    pub health_hidden: bool,
    pub inventory_capacity: bool,
    pub item_handles: bool,
    pub light: bool,
    pub party_icons: bool,
    pub native_icons: bool,
    pub npc_service: bool,
    pub native_objects: bool,
}

impl EntityFields {
    pub fn selected(selected_capabilities: &[u32]) -> Self {
        Self {
            native_icons: selected_capabilities.contains(&CAPABILITY_NATIVE_CREATURE_ICONS_V1),
            npc_service: selected_capabilities
                .contains(&crate::entity_names::CAPABILITY_NPC_SERVICE_ICON_V1),
            native_objects: selected_capabilities.contains(&CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1),
            actor_motion: selected_capabilities
                .contains(&crate::actor_motion::CAPABILITY_ACTOR_MOTION_V1),
            display_names: selected_capabilities
                .contains(&crate::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2),
            guild_emblems: selected_capabilities
                .contains(&crate::guild_emblem::CAPABILITY_GUILD_EMBLEM_V1),
            health_hidden: selected_capabilities.contains(&CAPABILITY_CREATURE_HEALTH_HIDDEN_V1),
            inventory_capacity: selected_capabilities
                .contains(&crate::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1),
            item_handles: selected_capabilities.contains(&CAPABILITY_ITEM_VIEW_MOVE_V1),
            light: selected_capabilities.contains(&CAPABILITY_WORLD_LIGHT_V1),
            party_icons: selected_capabilities
                .contains(&crate::party_skull::CAPABILITY_PARTY_SKULL_V1),
        }
    }

    const fn handles(item_handles: bool) -> Self {
        Self {
            actor_motion: false,
            display_names: false,
            guild_emblems: false,
            health_hidden: false,
            inventory_capacity: false,
            item_handles,
            light: false,
            party_icons: false,
            native_icons: false,
            npc_service: false,
            native_objects: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Player = 1,
    Creature = 2,
    Corpse = 3,
    GroundItem = 4,
    Npc = 5,
}

/// Runtime identity: the interest index identity bytes plus the actor generation (0 for objects).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntityRef {
    pub identity: [u8; ENTITY_IDENTITY_BYTES],
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityDetail {
    /// Players, creatures and NPCs.
    Actor {
        direction: StepDirection,
        appearance_ref: u32,
        health_percent: u8,
    },
    /// Full native icon list; an icon count of zero remains visible. A creature whose health the
    /// source hides carries that mark here too.
    ActorWithIcons {
        direction: StepDirection,
        appearance_ref: u32,
        health_percent: u8,
        icons: NativeCreatureIcons,
    },
    /// Corpses and ground items; a stack shows its quantity (at least 1).
    Object {
        item_definition_ref: u32,
        quantity: u32,
        /// The session's handle for the item, sent only under capability 4.
        item_handle: Option<ItemHandle>,
    },
    /// Exact pinned native Item resource, independent of its generation-local definition ref.
    ObjectWithAppearance {
        item_definition_ref: u32,
        quantity: u32,
        item_handle: Option<ItemHandle>,
        appearance_id: NonZeroU16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldSpatialEntity {
    pub motion: Option<crate::actor_motion::ActorMotion>,
    /// Present on live actors only when capability WORLD_SPATIAL_ENTITIES_V2 was selected.
    pub display_name: Option<crate::entity_names::EntityDisplayName>,
    pub kind: EntityKind,
    pub entity: EntityRef,
    pub position: ActorPosition,
    pub detail: EntityDetail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSpatialEntitiesSnapshot {
    pub content_generation: [u8; CONTENT_GENERATION_BYTES],
    pub actor_position: ActorPosition,
    /// The session's own player; it must appear in `entities` at `actor_position`.
    pub own_identity: [u8; ENTITY_IDENTITY_BYTES],
    pub entities: Vec<WorldSpatialEntity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSpatialEntitiesDelta {
    pub content_generation: [u8; CONTENT_GENERATION_BYTES],
    pub actor_position: ActorPosition,
    pub enter: Vec<WorldSpatialEntity>,
    pub update: Vec<WorldSpatialEntity>,
    pub leave: Vec<EntityRef>,
}

fn actor_kind(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Player | EntityKind::Creature | EntityKind::Npc
    )
}

/// Only players and creatures carry `light` (§10.2); NPCs and objects never do.
pub fn lit_kind(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::Player | EntityKind::Creature)
}

fn validate_entity(entity: &WorldSpatialEntity) -> Result<(), WorldSpatialError> {
    if !(0..=15).contains(&entity.position.floor) {
        return Err(WorldSpatialError::Malformed);
    }
    match entity.detail {
        EntityDetail::Actor {
            health_percent,
            direction,
            ..
        } if actor_kind(entity.kind)
            && !direction.is_diagonal()
            && health_percent <= MAX_HEALTH_PERCENT
            && (entity.kind != EntityKind::Npc || health_percent == MAX_HEALTH_PERCENT) =>
        {
            Ok(())
        }
        EntityDetail::ActorWithIcons {
            health_percent,
            direction,
            icons,
            ..
        } if actor_kind(entity.kind)
            && !direction.is_diagonal()
            && health_percent <= MAX_HEALTH_PERCENT
            && (entity.kind != EntityKind::Npc || health_percent == MAX_HEALTH_PERCENT)
            && (entity.kind == EntityKind::Creature || !icons.health_hidden())
            && icons.iter().all(|icon| match icon.category {
                0 if icon.boss_shield() => entity.kind == EntityKind::Creature,
                0 => entity.kind == EntityKind::Player,
                1 => entity.kind == EntityKind::Creature,
                _ => false,
            }) =>
        {
            Ok(())
        }
        EntityDetail::Object {
            item_definition_ref,
            quantity,
            ..
        }
        | EntityDetail::ObjectWithAppearance {
            item_definition_ref,
            quantity,
            ..
        } if !actor_kind(entity.kind)
            && entity.entity.generation == 0
            && item_definition_ref != 0
            && quantity != 0 =>
        {
            Ok(())
        }
        _ => Err(WorldSpatialError::Malformed),
    }
}

pub(crate) fn encode_ref(entity: &EntityRef) -> Vec<u8> {
    let mut output = Vec::with_capacity(ENTITY_IDENTITY_BYTES + 14);
    push_tag(&mut output, 1, 2);
    push_varint(&mut output, ENTITY_IDENTITY_BYTES as u64);
    output.extend_from_slice(&entity.identity);
    if entity.generation != 0 {
        push_tag(&mut output, 2, 0);
        push_varint(&mut output, entity.generation);
    }
    output
}

/// With `item_handles` an object must carry its handle, which is encoded as field 10; without it
/// the handle is left out and the entry is the unchanged D85 entry. With `light`, a lit player or
/// creature carries fields 11-12; `light` is `None` for an unlit one.
fn encode_entity(
    entity: &WorldSpatialEntity,
    fields: EntityFields,
    light: Option<EntityLight>,
) -> Result<Vec<u8>, WorldSpatialError> {
    validate_entity(entity)?;
    if (fields.native_objects && !fields.item_handles)
        || (fields.npc_service && !fields.display_names)
    {
        return Err(WorldSpatialError::Malformed);
    }
    let mut output = Vec::with_capacity(96);
    push_tag(&mut output, 1, 0);
    push_varint(&mut output, entity.kind as u64);
    push_tag(&mut output, 2, 2);
    push_varint(&mut output, ENTITY_IDENTITY_BYTES as u64);
    output.extend_from_slice(&entity.entity.identity);
    if entity.entity.generation != 0 {
        push_tag(&mut output, 3, 0);
        push_varint(&mut output, entity.entity.generation);
    }
    let position = encode_position(&entity.position);
    push_tag(&mut output, 4, 2);
    push_varint(&mut output, position.len() as u64);
    output.extend_from_slice(&position);
    match entity.detail {
        EntityDetail::Actor {
            direction,
            appearance_ref,
            health_percent,
        }
        | EntityDetail::ActorWithIcons {
            direction,
            appearance_ref,
            health_percent,
            ..
        } => {
            push_tag(&mut output, 5, 0);
            push_varint(&mut output, direction as u64);
            for (field, value) in [(6, appearance_ref), (7, u32::from(health_percent))] {
                if value != 0 {
                    push_tag(&mut output, field, 0);
                    push_varint(&mut output, u64::from(value));
                }
            }
            if fields.native_icons
                && let EntityDetail::ActorWithIcons { icons, .. } = entity.detail
            {
                // A client without 803 knows no quest icon on a creature.
                for icon in icons
                    .iter()
                    .filter(|icon| fields.health_hidden || !icon.boss_shield())
                {
                    push_message(&mut output, 14, &native_icons::encode(icon));
                }
            }
            if fields.health_hidden
                && let EntityDetail::ActorWithIcons { icons, .. } = entity.detail
                && icons.health_hidden()
            {
                push_tag(&mut output, 17, 0);
                push_varint(&mut output, 1);
            }
            if let Some(light) = light {
                for (field, value) in [(11, light.level), (12, light.color)] {
                    if value != 0 {
                        push_tag(&mut output, field, 0);
                        push_varint(&mut output, u64::from(value));
                    }
                }
            }
        }
        EntityDetail::Object {
            item_definition_ref,
            quantity,
            item_handle,
        }
        | EntityDetail::ObjectWithAppearance {
            item_definition_ref,
            quantity,
            item_handle,
            ..
        } => {
            push_tag(&mut output, 8, 0);
            push_varint(&mut output, u64::from(item_definition_ref));
            push_tag(&mut output, 9, 0);
            push_varint(&mut output, u64::from(quantity));
            if fields.item_handles {
                let handle = item_handle.ok_or(WorldSpatialError::Malformed)?;
                push_tag(&mut output, 10, 0);
                push_varint(&mut output, handle.get());
            }
        }
    }
    if fields.native_objects
        && let EntityDetail::ObjectWithAppearance { appearance_id, .. } = entity.detail
    {
        push_tag(&mut output, 15, 0);
        push_varint(&mut output, u64::from(appearance_id.get()));
    }
    if fields.display_names && actor_kind(entity.kind) {
        let name = entity.display_name.ok_or(WorldSpatialError::Malformed)?;
        push_message(&mut output, 13, name.as_str()?.as_bytes());
        if fields.npc_service
            && let Some(icon) = name.npc_service
        {
            if entity.kind != EntityKind::Npc {
                return Err(WorldSpatialError::Malformed);
            }
            push_tag(&mut output, 18, 0);
            push_varint(&mut output, icon as u64);
        }
    } else if fields.display_names && entity.display_name.is_some() {
        return Err(WorldSpatialError::Malformed);
    }
    if fields.actor_motion && !actor_kind(entity.kind) && entity.motion.is_some() {
        return Err(WorldSpatialError::Malformed);
    }
    if fields.actor_motion
        && actor_kind(entity.kind)
        && let Some(motion) = entity.motion
    {
        push_message(&mut output, 16, &motion.encode()?);
    }
    if output.len() > entry_limit(fields) {
        return Err(WorldSpatialError::LimitExceeded);
    }
    Ok(output)
}

fn entry_limit(fields: EntityFields) -> usize {
    MAX_ENTITY_ENTRY_BYTES
        + if fields.actor_motion { 51 } else { 0 }
        + if fields.health_hidden {
            MAX_HEALTH_HIDDEN_BYTES
        } else {
            0
        }
        + if fields.display_names {
            crate::entity_names::MAX_ENTITY_DISPLAY_NAME_BYTES + 2
        } else {
            0
        }
}

fn payload_limit(fields: EntityFields) -> usize {
    MAX_SNAPSHOT_ENTITIES * entry_limit(fields) + 1024
}

fn once<T>(slot: &mut Option<T>, value: T) -> Result<(), WorldSpatialError> {
    if slot.replace(value).is_some() {
        return Err(WorldSpatialError::Malformed);
    }
    Ok(())
}

fn identity_bytes(input: &[u8]) -> Result<[u8; ENTITY_IDENTITY_BYTES], WorldSpatialError> {
    input.try_into().map_err(|_| WorldSpatialError::Malformed)
}

fn varint_u32(input: &[u8], cursor: &mut usize) -> Result<u32, WorldSpatialError> {
    u32::try_from(read_varint(input, cursor)?).map_err(|_| WorldSpatialError::Malformed)
}

pub(crate) fn decode_ref(input: &[u8]) -> Result<EntityRef, WorldSpatialError> {
    let mut cursor = 0;
    let (mut identity, mut generation) = (None, None);
    while cursor < input.len() {
        match read_varint(input, &mut cursor)? {
            0x0a => once(
                &mut identity,
                identity_bytes(read_bytes(input, &mut cursor)?)?,
            )?,
            0x10 => once(&mut generation, read_varint(input, &mut cursor)?)?,
            _ => return Err(WorldSpatialError::Malformed),
        }
    }
    Ok(EntityRef {
        identity: identity.ok_or(WorldSpatialError::Malformed)?,
        generation: generation.unwrap_or(0),
    })
}

/// Field 10 is accepted only with `item_handles`, and then required on objects and refused on
/// actors. Fields 11-12 are accepted only with `light` and only on players and creatures; the
/// level is 1..=255 and the color needs a level. The light is `None` for an unlit entry.
fn decode_entity(
    input: &[u8],
    fields: EntityFields,
) -> Result<(WorldSpatialEntity, Option<EntityLight>), WorldSpatialError> {
    if (fields.native_objects && !fields.item_handles)
        || (fields.npc_service && !fields.display_names)
    {
        return Err(WorldSpatialError::Malformed);
    }
    if input.len() > entry_limit(fields) {
        return Err(WorldSpatialError::LimitExceeded);
    }
    let mut cursor = 0;
    let (mut kind, mut identity, mut generation, mut position) = (None, None, None, None);
    let (mut direction, mut appearance, mut health) = (None, None, None);
    let (mut item, mut quantity, mut handle) = (None, None, None);
    let mut native_appearance = None;
    let (mut light_level, mut light_color) = (None, None);
    let mut display_name = None;
    let mut npc_service = None;
    let mut native_icons = NativeCreatureIcons::default();
    let mut motion = None;
    while cursor < input.len() {
        match read_varint(input, &mut cursor)? {
            0x08 => once(&mut kind, varint_u32(input, &mut cursor)?)?,
            0x12 => once(
                &mut identity,
                identity_bytes(read_bytes(input, &mut cursor)?)?,
            )?,
            0x18 => once(&mut generation, read_varint(input, &mut cursor)?)?,
            0x22 => once(
                &mut position,
                decode_position(read_bytes(input, &mut cursor)?)?,
            )?,
            0x28 => once(&mut direction, varint_u32(input, &mut cursor)?)?,
            0x30 => once(&mut appearance, varint_u32(input, &mut cursor)?)?,
            0x38 => once(&mut health, varint_u32(input, &mut cursor)?)?,
            0x40 => once(&mut item, varint_u32(input, &mut cursor)?)?,
            0x48 => once(&mut quantity, varint_u32(input, &mut cursor)?)?,
            0x50 if fields.item_handles => once(&mut handle, read_varint(input, &mut cursor)?)?,
            0x58 if fields.light => once(&mut light_level, varint_u32(input, &mut cursor)?)?,
            0x60 if fields.light => once(&mut light_color, varint_u32(input, &mut cursor)?)?,
            0x78 if fields.native_objects => {
                let id = u16::try_from(varint_u32(input, &mut cursor)?)
                    .ok()
                    .and_then(NonZeroU16::new)
                    .ok_or(WorldSpatialError::Malformed)?;
                once(&mut native_appearance, id)?;
            }
            0x72 if fields.native_icons => {
                let icon = native_icons::decode(read_bytes(input, &mut cursor)?)?;
                if icon.boss_shield() && !fields.health_hidden {
                    return Err(WorldSpatialError::Malformed);
                }
                native_icons.push(icon)?
            }
            // Field 16: field 14 is capability 372's repeated native icons.
            0x82 if fields.actor_motion => once(
                &mut motion,
                crate::actor_motion::ActorMotion::decode(read_bytes(input, &mut cursor)?)?,
            )?,
            0x88 if fields.health_hidden => match read_varint(input, &mut cursor)? {
                1 if !native_icons.health_hidden() => {
                    native_icons = native_icons.with_health_hidden();
                }
                _ => return Err(WorldSpatialError::Malformed),
            },
            0x90 if fields.npc_service => {
                use crate::entity_names::NpcServiceIcon;
                let icon = match read_varint(input, &mut cursor)? {
                    2 => NpcServiceIcon::Trade,
                    5 => NpcServiceIcon::Travel,
                    7 => NpcServiceIcon::Hireling,
                    _ => return Err(WorldSpatialError::Malformed),
                };
                once(&mut npc_service, icon)?;
            }
            0x6a if fields.display_names => {
                let bytes = read_bytes(input, &mut cursor)?;
                if bytes.len() > crate::entity_names::MAX_ENTITY_DISPLAY_NAME_BYTES {
                    return Err(WorldSpatialError::LimitExceeded);
                }
                let name = std::str::from_utf8(bytes).map_err(|_| WorldSpatialError::Malformed)?;
                once(
                    &mut display_name,
                    crate::entity_names::EntityDisplayName::new(name)?,
                )?;
            }
            _ => return Err(WorldSpatialError::Malformed),
        }
    }
    let kind = match kind {
        Some(1) => EntityKind::Player,
        Some(2) => EntityKind::Creature,
        Some(3) => EntityKind::Corpse,
        Some(4) => EntityKind::GroundItem,
        Some(5) => EntityKind::Npc,
        _ => return Err(WorldSpatialError::Malformed),
    };
    let light = match (light_level, light_color) {
        (None, None) => None,
        (Some(level), color) if lit_kind(kind) => Some(EntityLight {
            level: u8::try_from(level)
                .ok()
                .filter(|level| *level != 0)
                .ok_or(WorldSpatialError::Malformed)?,
            color: u8::try_from(color.unwrap_or(0)).map_err(|_| WorldSpatialError::Malformed)?,
        }),
        _ => return Err(WorldSpatialError::Malformed),
    };
    if fields.display_names && actor_kind(kind) != display_name.is_some() {
        return Err(WorldSpatialError::Malformed);
    }
    if let Some(icon) = npc_service {
        if kind != EntityKind::Npc {
            return Err(WorldSpatialError::Malformed);
        }
        display_name
            .as_mut()
            .ok_or(WorldSpatialError::Malformed)?
            .npc_service = Some(icon);
    }
    if !actor_kind(kind) && motion.is_some() {
        return Err(WorldSpatialError::Malformed);
    }
    let detail = if actor_kind(kind) {
        if native_appearance.is_some() {
            return Err(WorldSpatialError::Malformed);
        }
        if item.is_some() || quantity.is_some() || handle.is_some() {
            return Err(WorldSpatialError::Malformed);
        }
        let direction = match direction {
            Some(1) => StepDirection::North,
            Some(2) => StepDirection::East,
            Some(3) => StepDirection::South,
            Some(4) => StepDirection::West,
            _ => return Err(WorldSpatialError::Malformed),
        };
        let appearance_ref = appearance.unwrap_or(0);
        let health_percent =
            u8::try_from(health.unwrap_or(0)).map_err(|_| WorldSpatialError::Malformed)?;
        if !native_icons.is_empty() {
            EntityDetail::ActorWithIcons {
                direction,
                appearance_ref,
                health_percent,
                icons: native_icons,
            }
        } else {
            EntityDetail::Actor {
                direction,
                appearance_ref,
                health_percent,
            }
        }
    } else {
        if direction.is_some()
            || appearance.is_some()
            || health.is_some()
            || !native_icons.is_empty()
        {
            return Err(WorldSpatialError::Malformed);
        }
        let item_handle = match handle {
            Some(handle) => Some(NonZeroU64::new(handle).ok_or(WorldSpatialError::Malformed)?),
            None if fields.item_handles => return Err(WorldSpatialError::Malformed),
            None => None,
        };
        let item_definition_ref = item.ok_or(WorldSpatialError::Malformed)?;
        let quantity = quantity.ok_or(WorldSpatialError::Malformed)?;
        if let Some(appearance_id) = native_appearance {
            EntityDetail::ObjectWithAppearance {
                item_definition_ref,
                quantity,
                item_handle,
                appearance_id,
            }
        } else {
            EntityDetail::Object {
                item_definition_ref,
                quantity,
                item_handle,
            }
        }
    };
    let entity = WorldSpatialEntity {
        motion,
        display_name,
        kind,
        entity: EntityRef {
            identity: identity.ok_or(WorldSpatialError::Malformed)?,
            generation: generation.unwrap_or(0),
        },
        position: position.ok_or(WorldSpatialError::Malformed)?,
        detail,
    };
    validate_entity(&entity)?;
    Ok((entity, light))
}

/// Encode-side check of a payload's lights: none without `light`, and otherwise each one lit
/// (level 1..=255) and naming a player or creature entry of the payload.
fn validate_lights<'a>(
    entities: impl Iterator<Item = &'a WorldSpatialEntity>,
    fields: EntityFields,
    lights: &EntityLights,
) -> Result<(), WorldSpatialError> {
    if lights.is_empty() {
        return Ok(());
    }
    if !fields.light || lights.values().any(|light| light.level == 0) {
        return Err(WorldSpatialError::Malformed);
    }
    let named = entities
        .filter(|entity| lit_kind(entity.kind) && lights.contains_key(&entity.entity.identity))
        .count();
    if named == lights.len() {
        Ok(())
    } else {
        Err(WorldSpatialError::Malformed)
    }
}

fn push_message(output: &mut Vec<u8>, field: u64, body: &[u8]) {
    push_tag(output, field, 2);
    push_varint(output, body.len() as u64);
    output.extend_from_slice(body);
}

fn push_header(
    output: &mut Vec<u8>,
    content_generation: &[u8; CONTENT_GENERATION_BYTES],
    actor_position: &ActorPosition,
) {
    push_message(output, 1, content_generation);
    push_message(output, 2, &encode_position(actor_position));
}

fn unique_identities<'a>(
    refs: impl Iterator<Item = &'a EntityRef>,
) -> Result<(), WorldSpatialError> {
    let mut seen = BTreeSet::new();
    for reference in refs {
        if !seen.insert(reference.identity) {
            return Err(WorldSpatialError::Malformed);
        }
    }
    Ok(())
}

/// ITEM-MOVE-WIRE-0 §4.1 (#1703 P2 4175400425): a handle names one item, so two objects of one
/// snapshot or delta never carry the same handle.
pub fn unique_item_handles<'a>(
    entities: impl Iterator<Item = &'a WorldSpatialEntity>,
) -> Result<(), WorldSpatialError> {
    let mut seen = BTreeSet::new();
    for entity in entities {
        if let EntityDetail::Object {
            item_handle: Some(handle),
            ..
        }
        | EntityDetail::ObjectWithAppearance {
            item_handle: Some(handle),
            ..
        } = entity.detail
            && !seen.insert(handle)
        {
            return Err(WorldSpatialError::Malformed);
        }
    }
    Ok(())
}

impl WorldSpatialEntity {
    /// Adjacent step forecasts describe only the observing player's next move.
    pub fn validate_forecast_owner(
        &self,
        own_identity: &[u8; ENTITY_IDENTITY_BYTES],
    ) -> Result<(), WorldSpatialError> {
        if self.entity.identity != *own_identity
            && self
                .motion
                .is_some_and(|motion| motion.prewalk_ms != [0; 8])
        {
            return Err(WorldSpatialError::Malformed);
        }
        Ok(())
    }
}

pub fn validate_snapshot(snapshot: &WorldSpatialEntitiesSnapshot) -> Result<(), WorldSpatialError> {
    if snapshot.entities.len() > MAX_SNAPSHOT_ENTITIES {
        return Err(WorldSpatialError::LimitExceeded);
    }
    unique_identities(snapshot.entities.iter().map(|entity| &entity.entity))?;
    unique_item_handles(snapshot.entities.iter())?;
    for entity in &snapshot.entities {
        entity.validate_forecast_owner(&snapshot.own_identity)?;
    }
    // The own actor is always included, at the position the header states.
    snapshot
        .entities
        .iter()
        .any(|entity| {
            entity.kind == EntityKind::Player
                && entity.entity.identity == snapshot.own_identity
                && entity.position == snapshot.actor_position
        })
        .then_some(())
        .ok_or(WorldSpatialError::Malformed)
}

pub fn validate_delta(delta: &WorldSpatialEntitiesDelta) -> Result<(), WorldSpatialError> {
    if !(0..=15).contains(&delta.actor_position.floor) {
        return Err(WorldSpatialError::Malformed);
    }
    if delta.enter.len() + delta.update.len() + delta.leave.len() > MAX_DELTA_ENTRIES {
        return Err(WorldSpatialError::LimitExceeded);
    }
    unique_identities(
        delta
            .enter
            .iter()
            .chain(&delta.update)
            .map(|entity| &entity.entity)
            .chain(&delta.leave),
    )?;
    unique_item_handles(delta.enter.iter().chain(&delta.update))
}

pub fn encode_world_spatial_entities_snapshot(
    snapshot: &WorldSpatialEntitiesSnapshot,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_snapshot(snapshot, EntityFields::handles(false), &EntityLights::new())
}

/// The snapshot for a session that selected capability 4: every object carries its item handle.
pub fn encode_world_spatial_entities_snapshot_with_item_handles(
    snapshot: &WorldSpatialEntitiesSnapshot,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_snapshot(snapshot, EntityFields::handles(true), &EntityLights::new())
}

/// The snapshot with the optional fields a session selected: item handles under capability 4 and
/// the `lights` of its players and creatures under capability 19.
pub fn encode_world_spatial_entities_snapshot_with_fields(
    snapshot: &WorldSpatialEntitiesSnapshot,
    fields: EntityFields,
    lights: &EntityLights,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_snapshot(snapshot, fields, lights)
}

fn encode_snapshot(
    snapshot: &WorldSpatialEntitiesSnapshot,
    fields: EntityFields,
    lights: &EntityLights,
) -> Result<Vec<u8>, WorldSpatialError> {
    validate_snapshot(snapshot)?;
    validate_lights(snapshot.entities.iter(), fields, lights)?;
    let mut output = Vec::new();
    push_header(
        &mut output,
        &snapshot.content_generation,
        &snapshot.actor_position,
    );
    push_message(&mut output, 3, &snapshot.own_identity);
    for entity in &snapshot.entities {
        let light = lights.get(&entity.entity.identity).copied();
        push_message(&mut output, 4, &encode_entity(entity, fields, light)?);
    }
    Ok(output)
}

pub fn encode_world_spatial_entities_delta(
    delta: &WorldSpatialEntitiesDelta,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_delta(delta, EntityFields::handles(false), &EntityLights::new())
}

/// The delta for a session that selected capability 4: every object carries its item handle.
pub fn encode_world_spatial_entities_delta_with_item_handles(
    delta: &WorldSpatialEntitiesDelta,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_delta(delta, EntityFields::handles(true), &EntityLights::new())
}

/// The delta with the optional fields a session selected, as for the snapshot. `lights` covers the
/// entered and updated entries.
pub fn encode_world_spatial_entities_delta_with_fields(
    delta: &WorldSpatialEntitiesDelta,
    fields: EntityFields,
    lights: &EntityLights,
) -> Result<Vec<u8>, WorldSpatialError> {
    encode_delta(delta, fields, lights)
}

fn encode_delta(
    delta: &WorldSpatialEntitiesDelta,
    fields: EntityFields,
    lights: &EntityLights,
) -> Result<Vec<u8>, WorldSpatialError> {
    validate_delta(delta)?;
    validate_lights(delta.enter.iter().chain(&delta.update), fields, lights)?;
    let mut output = Vec::new();
    push_header(
        &mut output,
        &delta.content_generation,
        &delta.actor_position,
    );
    for (field, list) in [(3, &delta.enter), (4, &delta.update)] {
        for entity in list {
            let light = lights.get(&entity.entity.identity).copied();
            push_message(&mut output, field, &encode_entity(entity, fields, light)?);
        }
    }
    for reference in &delta.leave {
        push_message(&mut output, 5, &encode_ref(reference));
    }
    Ok(output)
}

type Header = (
    Option<[u8; CONTENT_GENERATION_BYTES]>,
    Option<ActorPosition>,
);

fn decode_header_field(
    key: u64,
    payload: &[u8],
    cursor: &mut usize,
    header: &mut Header,
) -> Result<bool, WorldSpatialError> {
    match key {
        0x0a => {
            let bytes = read_bytes(payload, cursor)?
                .try_into()
                .map_err(|_| WorldSpatialError::Malformed)?;
            once(&mut header.0, bytes)?;
        }
        0x12 => once(
            &mut header.1,
            decode_position(read_bytes(payload, cursor)?)?,
        )?,
        _ => return Ok(false),
    }
    Ok(true)
}

pub fn decode_world_spatial_entities_snapshot(
    payload: &[u8],
) -> Result<WorldSpatialEntitiesSnapshot, WorldSpatialError> {
    decode_snapshot(payload, EntityFields::handles(false)).map(|(snapshot, _)| snapshot)
}

pub fn decode_world_spatial_entities_snapshot_with_item_handles(
    payload: &[u8],
) -> Result<WorldSpatialEntitiesSnapshot, WorldSpatialError> {
    decode_snapshot(payload, EntityFields::handles(true)).map(|(snapshot, _)| snapshot)
}

/// Decodes a snapshot with the optional fields a session selected, and the lights it carries.
pub fn decode_world_spatial_entities_snapshot_with_fields(
    payload: &[u8],
    fields: EntityFields,
) -> Result<(WorldSpatialEntitiesSnapshot, EntityLights), WorldSpatialError> {
    decode_snapshot(payload, fields)
}

fn decode_snapshot(
    payload: &[u8],
    fields: EntityFields,
) -> Result<(WorldSpatialEntitiesSnapshot, EntityLights), WorldSpatialError> {
    if payload.len() > payload_limit(fields) {
        return Err(WorldSpatialError::LimitExceeded);
    }
    let (mut cursor, mut header, mut own) = (0, (None, None), None);
    let (mut entities, mut lights) = (Vec::new(), EntityLights::new());
    while cursor < payload.len() {
        let key = read_varint(payload, &mut cursor)?;
        if decode_header_field(key, payload, &mut cursor, &mut header)? {
            continue;
        }
        match key {
            0x1a => once(&mut own, identity_bytes(read_bytes(payload, &mut cursor)?)?)?,
            0x22 => {
                if entities.len() == MAX_SNAPSHOT_ENTITIES {
                    return Err(WorldSpatialError::LimitExceeded);
                }
                let (entity, light) = decode_entity(read_bytes(payload, &mut cursor)?, fields)?;
                if let Some(light) = light {
                    lights.insert(entity.entity.identity, light);
                }
                entities.push(entity);
            }
            _ => return Err(WorldSpatialError::Malformed),
        }
    }
    let snapshot = WorldSpatialEntitiesSnapshot {
        content_generation: header.0.ok_or(WorldSpatialError::Malformed)?,
        actor_position: header.1.ok_or(WorldSpatialError::Malformed)?,
        own_identity: own.ok_or(WorldSpatialError::Malformed)?,
        entities,
    };
    validate_snapshot(&snapshot)?;
    Ok((snapshot, lights))
}

pub fn decode_world_spatial_entities_delta(
    payload: &[u8],
) -> Result<WorldSpatialEntitiesDelta, WorldSpatialError> {
    decode_delta(payload, EntityFields::handles(false)).map(|(delta, _)| delta)
}

pub fn decode_world_spatial_entities_delta_with_item_handles(
    payload: &[u8],
) -> Result<WorldSpatialEntitiesDelta, WorldSpatialError> {
    decode_delta(payload, EntityFields::handles(true)).map(|(delta, _)| delta)
}

/// Decodes a delta with the optional fields a session selected and the lights it carries.
/// Selected sidecars are validated. Use the sidecar decoder to retain their values.
pub fn decode_world_spatial_entities_delta_with_fields(
    payload: &[u8],
    fields: EntityFields,
) -> Result<(WorldSpatialEntitiesDelta, EntityLights), WorldSpatialError> {
    decode_delta(payload, fields)
}

fn decode_delta(
    payload: &[u8],
    fields: EntityFields,
) -> Result<(WorldSpatialEntitiesDelta, EntityLights), WorldSpatialError> {
    decode_world_spatial_entities_delta_with_sidecar(payload, fields)
        .map(|(delta, lights, _)| (delta, lights))
}

/// Decode negotiated spatial fields while retaining an icons-only replacement bundle.
pub fn decode_world_spatial_entities_delta_with_icons(
    payload: &[u8],
    fields: EntityFields,
) -> Result<
    (
        WorldSpatialEntitiesDelta,
        EntityLights,
        Option<Vec<crate::party_skull::PartyIcon>>,
    ),
    WorldSpatialError,
> {
    let fields = EntityFields {
        guild_emblems: false,
        inventory_capacity: false,
        ..fields
    };
    let (delta, lights, sidecar) =
        decode_world_spatial_entities_delta_with_sidecar(payload, fields)?;
    let icons = match sidecar {
        Some(DeltaSidecar::PartyIcons(icons)) => Some(icons),
        Some(_) => return Err(WorldSpatialError::Malformed),
        None => None,
    };
    Ok((delta, lights, icons))
}

/// The one optional bundle a header-only type-2 delta carries instead of entity changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaSidecar {
    /// Field 6 under capability 134: every visible player's party icons.
    PartyIcons(Vec<crate::party_skull::PartyIcon>),
    /// Field 7 under capability 508: the own character's capacity.
    InventoryCapacity(crate::inventory_capacity::InventoryCapacity),
    /// Field 8 under capability 509: every visible player's guild emblem.
    GuildEmblems(Vec<crate::guild_emblem::GuildEmblem>),
}

/// A header-only delta that carries `sidecar` (fields 6-8); the session must have selected it.
pub fn encode_world_spatial_entities_sidecar_delta(
    content_generation: [u8; CONTENT_GENERATION_BYTES],
    actor_position: ActorPosition,
    sidecar: &DeltaSidecar,
) -> Result<Vec<u8>, WorldSpatialError> {
    let mut payload = encode_world_spatial_entities_delta(&WorldSpatialEntitiesDelta {
        content_generation,
        actor_position,
        enter: Vec::new(),
        update: Vec::new(),
        leave: Vec::new(),
    })?;
    let (field, body) = match sidecar {
        DeltaSidecar::PartyIcons(icons) => (
            6,
            crate::party_skull::encode_party_icons(icons)
                .map_err(|_| WorldSpatialError::Malformed)?,
        ),
        DeltaSidecar::InventoryCapacity(capacity) => (7, capacity.encode()?),
        DeltaSidecar::GuildEmblems(emblems) => {
            (8, crate::guild_emblem::encode_guild_emblems(emblems)?)
        }
    };
    push_message(&mut payload, field, &body);
    Ok(payload)
}

/// Decode negotiated spatial fields and the optional sidecar a header-only delta carries.
pub fn decode_world_spatial_entities_delta_with_sidecar(
    payload: &[u8],
    fields: EntityFields,
) -> Result<
    (
        WorldSpatialEntitiesDelta,
        EntityLights,
        Option<DeltaSidecar>,
    ),
    WorldSpatialError,
> {
    if payload.len() > payload_limit(fields) {
        return Err(WorldSpatialError::LimitExceeded);
    }
    let (mut cursor, mut header) = (0, (None, None));
    let (mut enter, mut update, mut leave) = (Vec::new(), Vec::new(), Vec::new());
    let (mut entries, mut lights) = (0_usize, EntityLights::new());
    let mut sidecar = None;
    while cursor < payload.len() {
        let key = read_varint(payload, &mut cursor)?;
        if decode_header_field(key, payload, &mut cursor, &mut header)? {
            continue;
        }
        let selected = match key {
            0x32 => fields.party_icons,
            0x3a => fields.inventory_capacity,
            0x42 => fields.guild_emblems,
            _ => false,
        };
        if selected {
            if entries != 0 || cursor == payload.len() {
                return Err(WorldSpatialError::Malformed);
            }
            let body = read_bytes(payload, &mut cursor)?;
            sidecar = Some(match key {
                0x32 => DeltaSidecar::PartyIcons(
                    crate::party_skull::decode_party_icons(body)
                        .map_err(|_| WorldSpatialError::Malformed)?,
                ),
                0x3a => DeltaSidecar::InventoryCapacity(
                    crate::inventory_capacity::InventoryCapacity::decode(body)?,
                ),
                _ => DeltaSidecar::GuildEmblems(crate::guild_emblem::decode_guild_emblems(body)?),
            });
            // A sidecar-only delta cannot mix spatial changes or repeated sidecars.
            if cursor != payload.len() {
                return Err(WorldSpatialError::Malformed);
            }
            continue;
        }
        if !matches!(key, 0x1a | 0x22 | 0x2a) {
            return Err(WorldSpatialError::Malformed);
        }
        entries += 1;
        if entries > MAX_DELTA_ENTRIES {
            return Err(WorldSpatialError::LimitExceeded);
        }
        let body = read_bytes(payload, &mut cursor)?;
        if key == 0x2a {
            leave.push(decode_ref(body)?);
            continue;
        }
        let (entity, light) = decode_entity(body, fields)?;
        if let Some(light) = light {
            lights.insert(entity.entity.identity, light);
        }
        if key == 0x1a {
            enter.push(entity);
        } else {
            update.push(entity);
        }
    }
    let delta = WorldSpatialEntitiesDelta {
        content_generation: header.0.ok_or(WorldSpatialError::Malformed)?,
        actor_position: header.1.ok_or(WorldSpatialError::Malformed)?,
        enter,
        update,
        leave,
    };
    validate_delta(&delta)?;
    Ok((delta, lights, sidecar))
}

/// What a client decoded from a domain-1 snapshot, by the revision its negotiation selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldSpatialSnapshotView {
    OwnActor(WorldSpatialObservation),
    Entities(WorldSpatialEntitiesSnapshot),
}

/// What a client decoded from a domain-1 delta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldSpatialDeltaView {
    OwnActor(WorldSpatialObservation),
    Entities(WorldSpatialEntitiesDelta),
}

/// Client decode of a domain-1 snapshot. Type 2 is accepted only when the session selected
/// capability 6; otherwise it is an unnegotiated type and fails closed. Its objects carry item
/// handles exactly when the session also selected capability 4. Its players and creatures may
/// carry `light` only when it selected capability 19; this view drops the lights
/// ([`decode_world_spatial_snapshot_view_lit`] keeps them).
pub fn decode_world_spatial_snapshot_view(
    selected_capabilities: &[u32],
    snapshot_type: u32,
    payload: &[u8],
) -> Result<WorldSpatialSnapshotView, WorldSpatialError> {
    decode_world_spatial_snapshot_view_lit(selected_capabilities, snapshot_type, payload)
        .map(|(view, _)| view)
}

/// [`decode_world_spatial_snapshot_view`] with the lights of the type 2 entries (none for type 1).
pub fn decode_world_spatial_snapshot_view_lit(
    selected_capabilities: &[u32],
    snapshot_type: u32,
    payload: &[u8],
) -> Result<(WorldSpatialSnapshotView, EntityLights), WorldSpatialError> {
    match snapshot_type {
        crate::world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1 => decode_world_spatial(payload)
            .map(|own| (WorldSpatialSnapshotView::OwnActor(own), EntityLights::new())),
        SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2
            if selected_capabilities.contains(&CAPABILITY_WORLD_SPATIAL_ENTITIES) =>
        {
            decode_snapshot(payload, EntityFields::selected(selected_capabilities))
                .map(|(snapshot, lights)| (WorldSpatialSnapshotView::Entities(snapshot), lights))
        }
        _ => Err(WorldSpatialError::Malformed),
    }
}

/// Client decode of a domain-1 delta, gated like the snapshot.
pub fn decode_world_spatial_delta_view(
    selected_capabilities: &[u32],
    delta_type: u32,
    payload: &[u8],
) -> Result<WorldSpatialDeltaView, WorldSpatialError> {
    decode_world_spatial_delta_view_lit(selected_capabilities, delta_type, payload)
        .map(|(view, _)| view)
}

/// [`decode_world_spatial_delta_view`] with the lights of the entered and updated entries.
pub fn decode_world_spatial_delta_view_lit(
    selected_capabilities: &[u32],
    delta_type: u32,
    payload: &[u8],
) -> Result<(WorldSpatialDeltaView, EntityLights), WorldSpatialError> {
    match delta_type {
        crate::world_spatial::DELTA_TYPE_WORLD_SPATIAL_V1 => decode_world_spatial(payload)
            .map(|own| (WorldSpatialDeltaView::OwnActor(own), EntityLights::new())),
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2
            if selected_capabilities.contains(&CAPABILITY_WORLD_SPATIAL_ENTITIES) =>
        {
            decode_delta(payload, EntityFields::selected(selected_capabilities))
                .map(|(delta, lights)| (WorldSpatialDeltaView::Entities(delta), lights))
        }
        _ => Err(WorldSpatialError::Malformed),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    #[path = "capability_tests.rs"]
    mod capability_tests;
    #[path = "entity_names_tests.rs"]
    mod entity_names_tests;

    use super::*;
    use crate::world_spatial::{
        DELTA_TYPE_WORLD_SPATIAL_V1, SNAPSHOT_TYPE_WORLD_SPATIAL_V1, encode_world_spatial,
    };
    use serde_json::Value;

    /// The entry codecs without `light`, as the D85 and capability 4 tests use them.
    fn encode_entity(
        entity: &WorldSpatialEntity,
        item_handles: bool,
    ) -> Result<Vec<u8>, WorldSpatialError> {
        super::encode_entity(entity, EntityFields::handles(item_handles), None)
    }

    fn decode_entity(
        input: &[u8],
        item_handles: bool,
    ) -> Result<WorldSpatialEntity, WorldSpatialError> {
        super::decode_entity(input, EntityFields::handles(item_handles)).map(|(entity, _)| entity)
    }

    const PROTOCOL_REGISTRY: &str = crate::PROTOCOL_OTERYN_V1_REGISTRY_JSON;
    const RESOURCE_REGISTRY: &str = crate::RESOURCE_LIMITS_REGISTRY_JSON;

    fn id(n: u32) -> EntityRef {
        let mut identity = [0_u8; ENTITY_IDENTITY_BYTES];
        identity[12..].copy_from_slice(&n.to_be_bytes());
        EntityRef {
            identity,
            generation: 0,
        }
    }

    fn at(x: i32) -> ActorPosition {
        ActorPosition { x, y: 7, floor: 7 }
    }

    #[test]
    fn diagonal_intent_profile_never_widens_entity_facing() {
        for direction in [
            StepDirection::NorthEast,
            StepDirection::SouthEast,
            StepDirection::SouthWest,
            StepDirection::NorthWest,
        ] {
            let mut entity = actor(EntityKind::Creature, 5);
            entity.detail = EntityDetail::Actor {
                direction,
                appearance_ref: 1,
                health_percent: 100,
            };
            assert!(encode_entity(&entity, false).is_err());
            entity.detail = EntityDetail::ActorWithIcons {
                direction,
                appearance_ref: 1,
                health_percent: 100,
                icons: NativeCreatureIcons::new(&[NativeCreatureIcon {
                    category: 1,
                    id: 6,
                    count: 1,
                }])
                .expect("qualified creature icon"),
            };
            assert!(
                super::encode_entity(
                    &entity,
                    EntityFields::selected(&[CAPABILITY_NATIVE_CREATURE_ICONS_V1]),
                    None,
                )
                .is_err()
            );
        }
    }

    fn actor(kind: EntityKind, n: u32) -> WorldSpatialEntity {
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind,
            entity: EntityRef {
                generation: u64::MAX,
                ..id(n)
            },
            position: at(n as i32),
            detail: EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: u32::MAX,
                health_percent: 100,
            },
        }
    }

    fn object(kind: EntityKind, n: u32) -> WorldSpatialEntity {
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind,
            entity: id(n),
            position: at(n as i32),
            detail: EntityDetail::Object {
                item_definition_ref: u32::MAX,
                quantity: u32::MAX,
                item_handle: None,
            },
        }
    }

    fn snapshot(entities: Vec<WorldSpatialEntity>) -> WorldSpatialEntitiesSnapshot {
        WorldSpatialEntitiesSnapshot {
            content_generation: [0xab; 32],
            actor_position: at(0),
            own_identity: id(0).identity,
            entities,
        }
    }

    fn own() -> WorldSpatialEntity {
        let mut own = actor(EntityKind::Player, 0);
        own.position = at(0);
        own
    }

    fn delta(n_enter: usize, n_update: usize, n_leave: usize) -> WorldSpatialEntitiesDelta {
        let mut next = 1_u32;
        let mut take = |count: usize| {
            (0..count)
                .map(|_| {
                    next += 1;
                    next
                })
                .collect::<Vec<_>>()
        };
        WorldSpatialEntitiesDelta {
            content_generation: [0xab; 32],
            actor_position: at(0),
            enter: take(n_enter)
                .into_iter()
                .map(|n| actor(EntityKind::Creature, n))
                .collect(),
            update: take(n_update)
                .into_iter()
                .map(|n| object(EntityKind::Corpse, n))
                .collect(),
            leave: take(n_leave).into_iter().map(id).collect(),
        }
    }

    #[test]
    fn npc_is_an_actor_entry_within_the_entry_bound_and_never_an_object() {
        let npc = actor(EntityKind::Npc, 9);
        let entry = encode_entity(&npc, false).expect("entry");
        assert!(entry.len() <= MAX_ENTITY_ENTRY_BYTES);
        let mut object_npc = object(EntityKind::Npc, 9);
        assert!(encode_entity(&object_npc, false).is_err());
        object_npc.detail = npc.detail;
        assert!(encode_entity(&object_npc, false).is_ok());
        for health_percent in [0, 99, 101] {
            let mut bad = actor(EntityKind::Npc, 9);
            bad.detail = EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent,
            };
            assert!(encode_entity(&bad, false).is_err(), "{health_percent}");
        }
        // Decode: field 7 below 100 or omitted is rejected; a creature still accepts below 100.
        let wire = |health: Option<u8>, kind: EntityKind| {
            let mut e = actor(kind, 9);
            e.detail = EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent: 100,
            };
            let mut bytes = encode_entity(&e, false).expect("entry");
            let at = bytes
                .windows(2)
                .position(|w| w == [0x38, 100])
                .expect("health");
            bytes.drain(at..at + 2);
            if let Some(h) = health {
                bytes.extend_from_slice(&[0x38, h]);
            }
            bytes
        };
        for health in [Some(99), Some(0), None] {
            assert!(decode_entity(&wire(health, EntityKind::Npc), false).is_err());
        }
        assert!(decode_entity(&wire(Some(100), EntityKind::Npc), false).is_ok());
        assert!(decode_entity(&wire(Some(99), EntityKind::Creature), false).is_ok());
    }

    #[test]
    fn snapshot_round_trips_every_kind_and_256_maximum_entries_fit_the_bound() {
        let mixed = snapshot(vec![
            own(),
            actor(EntityKind::Creature, 1),
            object(EntityKind::Corpse, 2),
            object(EntityKind::GroundItem, 3),
            actor(EntityKind::Npc, 4),
        ]);
        let bytes = encode_world_spatial_entities_snapshot(&mixed).expect("encode");
        assert_eq!(decode_world_spatial_entities_snapshot(&bytes), Ok(mixed));

        let mut entities = vec![own()];
        entities.extend((1..256).map(|n| actor(EntityKind::Creature, n)));
        let full = snapshot(entities);
        let bytes = encode_world_spatial_entities_snapshot(&full).expect("256 entities");
        assert!(
            bytes.len() <= MAX_WORLD_SPATIAL_ENTITIES_PAYLOAD_BYTES,
            "{}",
            bytes.len()
        );
        assert_eq!(
            decode_world_spatial_entities_snapshot(&bytes),
            Ok(full.clone())
        );
        // The largest single entry (all varints at maximum) stays within 128 B.
        assert!(
            encode_entity(&full.entities[1], false)
                .expect("entry")
                .len()
                <= MAX_ENTITY_ENTRY_BYTES
        );

        // max + 1 is refused on encode and on decode.
        let mut over = full;
        over.entities.push(actor(EntityKind::Creature, 256));
        assert_eq!(
            encode_world_spatial_entities_snapshot(&over),
            Err(WorldSpatialError::LimitExceeded)
        );
        let mut raw = bytes;
        let entry = encode_entity(&actor(EntityKind::Creature, 256), false).expect("entry");
        push_message(&mut raw, 4, &entry);
        assert_eq!(
            decode_world_spatial_entities_snapshot(&raw),
            Err(WorldSpatialError::LimitExceeded)
        );
    }

    #[test]
    fn a_full_snapshot_with_every_entry_lit_at_maximum_stays_within_the_bounds() {
        // WORLDINT0-RL-20: the 6 light bytes keep each entry within 128 B and the payload within
        // the decision 4.4 bound.
        let fields = EntityFields {
            actor_motion: false,
            display_names: false,
            guild_emblems: false,
            health_hidden: false,
            inventory_capacity: false,
            item_handles: true,
            light: true,
            party_icons: false,
            native_icons: false,
            npc_service: false,
            native_objects: false,
        };
        let mut entities = vec![own()];
        entities.extend((1..256).map(|n| actor(EntityKind::Creature, n)));
        let full = snapshot(entities);
        let max = EntityLight {
            level: 255,
            color: 255,
        };
        let lights: EntityLights = full
            .entities
            .iter()
            .map(|entity| (entity.entity.identity, max))
            .collect();
        let entry = super::encode_entity(&full.entities[1], fields, Some(max)).expect("entry");
        let plain = super::encode_entity(&full.entities[1], fields, None).expect("entry");
        assert_eq!(entry.len() - plain.len(), MAX_ENTITY_LIGHT_BYTES);
        assert!(entry.len() <= MAX_ENTITY_ENTRY_BYTES);
        let bytes = encode_world_spatial_entities_snapshot_with_fields(&full, fields, &lights)
            .expect("256 lit entities");
        assert!(bytes.len() <= MAX_WORLD_SPATIAL_ENTITIES_PAYLOAD_BYTES);
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_fields(&bytes, fields),
            Ok((full, lights))
        );
    }

    #[test]
    fn snapshot_requires_the_own_actor_and_unique_identities() {
        for bad in [
            snapshot(vec![actor(EntityKind::Creature, 1)]),
            snapshot(vec![actor(EntityKind::Creature, 0)]), // own identity as a creature
            snapshot(vec![own(), own()]),
            snapshot(vec![WorldSpatialEntity {
                position: at(9),
                ..own()
            }]),
        ] {
            assert_eq!(
                encode_world_spatial_entities_snapshot(&bad),
                Err(WorldSpatialError::Malformed)
            );
        }
    }

    #[test]
    fn delta_round_trips_and_bounds_enter_update_leave_at_256_total() {
        let small = delta(2, 1, 3);
        let bytes = encode_world_spatial_entities_delta(&small).expect("encode");
        assert_eq!(decode_world_spatial_entities_delta(&bytes), Ok(small));

        let full = delta(100, 100, 56);
        let bytes = encode_world_spatial_entities_delta(&full).expect("256 entries");
        assert!(bytes.len() <= MAX_WORLD_SPATIAL_ENTITIES_PAYLOAD_BYTES);
        assert_eq!(decode_world_spatial_entities_delta(&bytes), Ok(full));

        assert_eq!(
            encode_world_spatial_entities_delta(&delta(100, 100, 57)),
            Err(WorldSpatialError::LimitExceeded)
        );
        let mut raw = bytes;
        push_message(&mut raw, 5, &encode_ref(&id(999)));
        assert_eq!(
            decode_world_spatial_entities_delta(&raw),
            Err(WorldSpatialError::LimitExceeded)
        );
        // An identity appearing twice, even across lists, is refused.
        let mut twice = delta(1, 0, 0);
        twice.leave.push(twice.enter[0].entity);
        assert_eq!(
            encode_world_spatial_entities_delta(&twice),
            Err(WorldSpatialError::Malformed)
        );
    }

    #[test]
    fn decoders_fail_closed_on_malformed_entries() {
        let valid = encode_entity(&actor(EntityKind::Player, 1), false).expect("entry");
        let item = encode_entity(&object(EntityKind::GroundItem, 2), false).expect("entry");
        let wrap = |entry: &[u8]| {
            let mut bytes = Vec::new();
            push_header(&mut bytes, &[0xab; 32], &at(0));
            push_message(&mut bytes, 3, &id(0).identity);
            push_message(&mut bytes, 4, &encode_entity(&own(), false).expect("own"));
            push_message(&mut bytes, 4, entry);
            bytes
        };
        assert!(decode_world_spatial_entities_snapshot(&wrap(&valid)).is_ok());
        assert!(decode_world_spatial_entities_snapshot(&wrap(&item)).is_ok());
        let with = |base: &[u8], extra: &[u8]| [base, extra].concat();
        let cases: Vec<Vec<u8>> = vec![
            with(&valid, &[0x08, 0x02]),          // repeated kind
            with(&valid, &[0x50, 0x01]),          // unknown field
            with(&valid, &[0x40, 0x01]),          // item field on an actor
            with(&item, &[0x28, 0x01]),           // direction on an object
            vec![0x08, 0x06],                     // unknown kind
            vec![0x08, 0x00],                     // zero kind
            [&valid[..], &[0x38, 0x65]].concat(), // health 101 after 100: repeated
            valid[..valid.len() - 1].to_vec(),    // truncated
        ];
        for bad in cases {
            assert!(
                decode_world_spatial_entities_snapshot(&wrap(&bad)).is_err(),
                "{bad:?}"
            );
        }
        // Health above 100, missing direction, zero quantity and a short identity.
        let mut entity = actor(EntityKind::Creature, 5);
        entity.detail = EntityDetail::Actor {
            direction: StepDirection::North,
            appearance_ref: 0,
            health_percent: 101,
        };
        assert!(encode_entity(&entity, false).is_err());
        let mut no_quantity = object(EntityKind::Corpse, 5);
        no_quantity.detail = EntityDetail::Object {
            item_definition_ref: 1,
            quantity: 0,
            item_handle: None,
        };
        assert!(encode_entity(&no_quantity, false).is_err());
        assert!(
            encode_entity(
                &WorldSpatialEntity {
                    display_name: None,
                    kind: EntityKind::Corpse,
                    ..actor(EntityKind::Player, 1)
                },
                false
            )
            .is_err()
        );
        assert!(decode_entity(&[0x08, 0x01, 0x12, 0x02, 0, 0], false).is_err());
        assert_eq!(
            decode_world_spatial_entities_snapshot(
                &[0; MAX_WORLD_SPATIAL_ENTITIES_PAYLOAD_BYTES + 1]
            ),
            Err(WorldSpatialError::LimitExceeded)
        );
    }

    #[test]
    fn revisions_are_not_interchangeable_and_the_capability_gates_the_client_decode() {
        let entities = snapshot(vec![own(), actor(EntityKind::Creature, 1)]);
        let v2 = encode_world_spatial_entities_snapshot(&entities).expect("v2");
        // An old client reading the new payload as v1 fails closed.
        assert!(decode_world_spatial(&v2).is_err());
        // A new decoder reading a v1 payload as v2 fails closed.
        let v1 = encode_world_spatial(&WorldSpatialObservation {
            content_generation: [0xab; 32],
            actor_position: at(0),
        });
        assert!(decode_world_spatial_entities_snapshot(&v1).is_err());

        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        assert_eq!(
            decode_world_spatial_snapshot_view(&selected, 2, &v2),
            Ok(WorldSpatialSnapshotView::Entities(entities))
        );
        // Without the capability type 2 is an unnegotiated type; type 1 always decodes.
        assert!(decode_world_spatial_snapshot_view(&[], 2, &v2).is_err());
        assert!(decode_world_spatial_snapshot_view(&[1], 2, &v2).is_err());
        assert!(matches!(
            decode_world_spatial_snapshot_view(&[], SNAPSHOT_TYPE_WORLD_SPATIAL_V1, &v1),
            Ok(WorldSpatialSnapshotView::OwnActor(_))
        ));
        assert!(decode_world_spatial_snapshot_view(&selected, 3, &v2).is_err());
        let d = encode_world_spatial_entities_delta(&delta(1, 1, 1)).expect("delta");
        assert!(matches!(
            decode_world_spatial_delta_view(&selected, 2, &d),
            Ok(WorldSpatialDeltaView::Entities(_))
        ));
        assert!(decode_world_spatial_delta_view(&[], 2, &d).is_err());
        assert!(decode_world_spatial_delta_view(&[], DELTA_TYPE_WORLD_SPATIAL_V1, &v1).is_ok());
    }

    fn handled(kind: EntityKind, n: u32, handle: u64) -> WorldSpatialEntity {
        let mut entity = object(kind, n);
        entity.detail = EntityDetail::Object {
            item_definition_ref: u32::MAX,
            quantity: u32::MAX,
            item_handle: NonZeroU64::new(handle),
        };
        entity
    }

    fn without_handles(mut entities: Vec<WorldSpatialEntity>) -> Vec<WorldSpatialEntity> {
        for entity in &mut entities {
            if let EntityDetail::Object { item_handle, .. } = &mut entity.detail {
                *item_handle = None;
            }
        }
        entities
    }

    #[test]
    fn item_handles_are_carried_only_under_capability_4_and_round_trip_both_ways() {
        let with = snapshot(vec![
            own(),
            actor(EntityKind::Creature, 1),
            handled(EntityKind::Corpse, 2, u64::MAX),
            handled(EntityKind::GroundItem, 3, 1),
        ]);
        let plain = snapshot(without_handles(with.entities.clone()));

        // Capability 4: the handle round-trips, and the largest object entry stays within 128 B.
        let bytes =
            encode_world_spatial_entities_snapshot_with_item_handles(&with).expect("encode");
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_item_handles(&bytes),
            Ok(with.clone())
        );
        let entry = encode_entity(&with.entities[2], true).expect("entry");
        assert!(entry.len() <= MAX_ENTITY_ENTRY_BYTES, "{}", entry.len());

        // Without it the entry is the unchanged D85 entry, byte for byte, and decodes as before.
        let old = encode_world_spatial_entities_snapshot(&with).expect("encode");
        assert_eq!(
            old,
            encode_world_spatial_entities_snapshot(&plain).expect("plain")
        );
        assert_eq!(
            decode_world_spatial_entities_snapshot(&old),
            Ok(plain.clone())
        );

        // Each side refuses the other's entry.
        assert_eq!(
            decode_world_spatial_entities_snapshot(&bytes),
            Err(WorldSpatialError::Malformed)
        );
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_item_handles(&old),
            Err(WorldSpatialError::Malformed)
        );
        assert_eq!(
            encode_world_spatial_entities_snapshot_with_item_handles(&plain),
            Err(WorldSpatialError::Malformed)
        );

        // Deltas follow the same rule.
        let mut change = delta(1, 0, 1);
        change.update = vec![handled(EntityKind::Corpse, 7, 42)];
        let bytes = encode_world_spatial_entities_delta_with_item_handles(&change).expect("delta");
        assert_eq!(
            decode_world_spatial_entities_delta_with_item_handles(&bytes),
            Ok(change.clone())
        );
        assert!(decode_world_spatial_entities_delta(&bytes).is_err());
        let old = encode_world_spatial_entities_delta(&change).expect("delta");
        assert!(decode_world_spatial_entities_delta_with_item_handles(&old).is_err());

        // The client view decoders pick the codec from the selected capabilities.
        let both = [
            CAPABILITY_ITEM_VIEW_MOVE_V1,      // ITEM_VIEW_MOVE_V1
            CAPABILITY_WORLD_SPATIAL_ENTITIES, // WORLD_SPATIAL_ENTITIES
        ];
        let handled_bytes =
            encode_world_spatial_entities_snapshot_with_item_handles(&with).expect("encode");
        assert_eq!(
            decode_world_spatial_snapshot_view(
                &both,
                SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &handled_bytes
            ),
            Ok(WorldSpatialSnapshotView::Entities(with))
        );
        assert!(
            decode_world_spatial_snapshot_view(
                &[CAPABILITY_WORLD_SPATIAL_ENTITIES],
                SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &handled_bytes
            )
            .is_err()
        );
        assert!(
            decode_world_spatial_delta_view(&both, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, &bytes)
                .is_ok()
        );
    }

    #[test]
    fn item_handle_field_fails_closed_when_zero_repeated_or_on_an_actor() {
        let item = encode_entity(&handled(EntityKind::GroundItem, 2, 9), true).expect("entry");
        let actor_entry = encode_entity(&actor(EntityKind::Creature, 1), true).expect("actor");
        let plain_item = encode_entity(&object(EntityKind::Corpse, 3), false).expect("entry");
        for bad in [
            [&item[..], &[0x50, 0x01]].concat(),        // repeated handle
            [&actor_entry[..], &[0x50, 0x01]].concat(), // handle on an actor
            [&plain_item[..], &[0x50, 0x00]].concat(),  // zero handle
            plain_item.clone(),                         // object without a handle
        ] {
            assert_eq!(
                decode_entity(&bad, true),
                Err(WorldSpatialError::Malformed),
                "{bad:?}"
            );
        }
        assert!(decode_entity(&item, true).is_ok());
        assert!(decode_entity(&actor_entry, true).is_ok());
    }

    #[test]
    fn a_repeated_item_handle_fails_closed_on_encode_and_decode() {
        // Snapshot: two objects naming one handle are refused both ways.
        let twice = snapshot(vec![
            own(),
            handled(EntityKind::Corpse, 20, 5),
            handled(EntityKind::GroundItem, 21, 5),
        ]);
        assert_eq!(
            encode_world_spatial_entities_snapshot_with_item_handles(&twice),
            Err(WorldSpatialError::Malformed)
        );
        let once = snapshot(vec![own(), handled(EntityKind::Corpse, 20, 5)]);
        let mut bytes =
            encode_world_spatial_entities_snapshot_with_item_handles(&once).expect("encode");
        let extra = encode_entity(&handled(EntityKind::GroundItem, 21, 5), true).expect("entry");
        push_message(&mut bytes, 4, &extra);
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_item_handles(&bytes),
            Err(WorldSpatialError::Malformed)
        );

        // Delta: an entering and an updated object naming one handle are refused both ways.
        let mut change = delta(0, 0, 0);
        change.enter = vec![handled(EntityKind::GroundItem, 21, 5)];
        change.update = vec![handled(EntityKind::Corpse, 20, 5)];
        assert_eq!(
            encode_world_spatial_entities_delta_with_item_handles(&change),
            Err(WorldSpatialError::Malformed)
        );
        change.update.clear();
        let mut bytes =
            encode_world_spatial_entities_delta_with_item_handles(&change).expect("delta");
        let extra = encode_entity(&handled(EntityKind::Corpse, 20, 5), true).expect("entry");
        push_message(&mut bytes, 4, &extra);
        assert_eq!(
            decode_world_spatial_entities_delta_with_item_handles(&bytes),
            Err(WorldSpatialError::Malformed)
        );

        // Distinct handles stay valid.
        change.update = vec![handled(EntityKind::Corpse, 20, 6)];
        assert!(encode_world_spatial_entities_delta_with_item_handles(&change).is_ok());
    }

    #[test]
    fn published_visibility_limits_match_negotiated_profiles() {
        let schema =
            include_str!("../../../docs/contracts/protocol-oteryn/v1/world_spatial_v1.proto");
        let prose =
            include_str!("../../../docs/contracts/protocol-oteryn/v1/world-spatial-entities-v2.md");
        for (profile, display_names, actor_motion) in [
            ("Neither", false, false),
            ("286 only", true, false),
            ("502 only", false, true),
            ("286 and 502", true, true),
        ] {
            let fields = EntityFields {
                display_names,
                actor_motion,
                ..EntityFields::default()
            };
            let row = format!(
                "| {profile} | {} | {} |",
                entry_limit(fields),
                payload_limit(fields)
            );
            for contract in [schema, prose] {
                assert!(contract.contains(&row), "missing profile limits: {row}");
            }
        }
    }

    #[test]
    fn registries_bind_capability_6_the_type_2_payloads_and_the_limits() {
        let protocol: Value = serde_json::from_str(PROTOCOL_REGISTRY).expect("protocol registry");
        let capabilities = protocol["capabilities"].as_array().expect("capabilities");
        let matching: Vec<_> = capabilities
            .iter()
            .filter(|c| c["id"] == CAPABILITY_WORLD_SPATIAL_ENTITIES)
            .collect();
        assert_eq!(matching.len(), 1);
        assert_eq!(matching[0]["name"], "WORLD_SPATIAL_ENTITIES");
        assert_eq!(matching[0]["state_domains"], serde_json::json!([1]));
        assert_eq!(matching[0]["command_types"], serde_json::json!([]));
        // VIS-3 offers it.
        assert_eq!(matching[0]["offered"], true);

        let domain = protocol["state_domains"]
            .as_array()
            .expect("state_domains")
            .iter()
            .find(|domain| domain["id"] == 1)
            .expect("domain 1");
        let fields = EntityFields {
            actor_motion: true,
            display_names: true,
            ..EntityFields::default()
        };
        let bound = payload_limit(fields) as u64;
        for (key, id, name) in [
            (
                "delta_types",
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                "WORLD_SPATIAL_ENTITIES_DELTA_V2",
            ),
            (
                "snapshot_types",
                SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                "WORLD_SPATIAL_ENTITIES_SNAPSHOT_V2",
            ),
        ] {
            let types = domain[key].as_array().expect("types");
            assert_eq!(types.len(), 2, "{key}: v1 and v2 only");
            let v1 = &types[0];
            assert_eq!(
                (v1["id"].as_u64(), v1["max_payload_bytes"].as_u64()),
                (Some(1), Some(64))
            );
            assert!(
                v1.get("capability").is_none(),
                "v1 is never capability-gated"
            );
            let v2 = &types[1];
            assert_eq!(v2["id"], id);
            assert_eq!(v2["name"], name);
            assert_eq!(v2["capability"], CAPABILITY_WORLD_SPATIAL_ENTITIES);
            assert_eq!(v2["max_payload_bytes"].as_u64(), Some(bound));
            assert!(v2["payload_schema"].as_str().is_some_and(|s| {
                s.starts_with("docs/contracts/protocol-oteryn/v1/world_spatial_v1.proto#")
            }));
        }
        assert_eq!(bound, 256 * entry_limit(fields) as u64 + 1024);

        let resources: Value = serde_json::from_str(RESOURCE_REGISTRY).expect("resource registry");
        let entries = resources["entries"].as_array().expect("entries");
        let limit = |row: &str| {
            entries
                .iter()
                .find(|e| e["id"] == row)
                .and_then(|e| e["hard_maximum"].as_u64())
        };
        assert_eq!(limit("MOVE-RL-11"), Some(MAX_SNAPSHOT_ENTITIES as u64));
        assert_eq!(limit("MOVE-RL-08"), Some(MAX_DELTA_ENTRIES as u64));
        assert_eq!(limit("MOVE-RL-10"), Some(MAX_SNAPSHOT_ENTITIES as u64));
    }

    #[test]
    fn npc_service_is_negotiated_and_only_accepted_on_npcs() -> Result<(), WorldSpatialError> {
        use crate::entity_names::{EntityDisplayName, NpcServiceIcon};
        let fields = EntityFields::selected(&[286, 809]);
        let old = EntityFields::selected(&[286]);
        let mut npc = actor(EntityKind::Npc, 9);
        let mut name = EntityDisplayName::new("Captain")?;
        npc.display_name = Some(name);
        let legacy = super::encode_entity(&npc, old, None)?;
        for icon in [
            NpcServiceIcon::Travel,
            NpcServiceIcon::Trade,
            NpcServiceIcon::Hireling,
        ] {
            name.npc_service = Some(icon);
            npc.display_name = Some(name);
            let mut wire = super::encode_entity(&npc, fields, None)?;
            assert_eq!(super::decode_entity(&wire, fields)?.0, npc);
            assert_eq!(super::encode_entity(&npc, old, None)?, legacy);
            assert!(super::decode_entity(&wire, old).is_err());
            wire.extend_from_slice(&[0x90, 1, 2]);
            assert!(super::decode_entity(&wire, fields).is_err());
        }
        npc.kind = EntityKind::Creature;
        assert!(super::encode_entity(&npc, fields, None).is_err());
        Ok(())
    }

    const LIT: EntityFields = EntityFields {
        actor_motion: false,
        display_names: false,
        guild_emblems: false,
        health_hidden: false,
        inventory_capacity: false,
        item_handles: false,
        light: true,
        party_icons: false,
        native_icons: false,
        npc_service: false,
        native_objects: false,
    };
    const BRIGHTEST: EntityLight = EntityLight {
        level: u8::MAX,
        color: u8::MAX,
    };

    fn lit(entities: &[&WorldSpatialEntity], light: EntityLight) -> EntityLights {
        entities
            .iter()
            .map(|entity| (entity.entity.identity, light))
            .collect()
    }

    #[test]
    fn light_is_carried_only_under_capability_19_on_players_and_creatures() {
        let creature = actor(EntityKind::Creature, 1);
        let mixed = snapshot(vec![
            own(),
            creature,
            actor(EntityKind::Npc, 2),
            object(EntityKind::Corpse, 3),
            actor(EntityKind::Creature, 4),
        ]);
        let lights = lit(&[&mixed.entities[0], &creature], BRIGHTEST);
        let bytes =
            encode_world_spatial_entities_snapshot_with_fields(&mixed, LIT, &lights).expect("lit");
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_fields(&bytes, LIT),
            Ok((mixed.clone(), lights.clone()))
        );
        // The largest lit entry adds at most WORLDINT0-RL-20 bytes and stays within 128 B.
        let plain = encode_entity(&creature, false).expect("plain");
        let entry = super::encode_entity(&creature, LIT, Some(BRIGHTEST)).expect("entry");
        assert_eq!(entry.len() - plain.len(), MAX_ENTITY_LIGHT_BYTES);
        assert!(entry.len() <= MAX_ENTITY_ENTRY_BYTES, "{}", entry.len());
        // Without capability 19 the same payload fails closed, and the plain entry is unchanged.
        assert!(decode_world_spatial_entities_snapshot(&bytes).is_err());
        assert!(
            decode_world_spatial_entities_snapshot_with_fields(&bytes, EntityFields::default())
                .is_err()
        );
        assert!(
            encode_world_spatial_entities_snapshot_with_fields(
                &mixed,
                EntityFields::default(),
                &lights
            )
            .is_err()
        );
        let unlit =
            encode_world_spatial_entities_snapshot_with_fields(&mixed, LIT, &EntityLights::new())
                .expect("unlit");
        assert_eq!(
            unlit,
            encode_world_spatial_entities_snapshot(&mixed).expect("v2")
        );
        // A color of 0 is omitted; the level alone round-trips.
        let dim = lit(&[&creature], EntityLight { level: 3, color: 0 });
        let bytes =
            encode_world_spatial_entities_snapshot_with_fields(&mixed, LIT, &dim).expect("dim");
        assert_eq!(
            decode_world_spatial_entities_snapshot_with_fields(&bytes, LIT),
            Ok((mixed.clone(), dim))
        );
        // The encoder refuses a light on an NPC, an object, an absent entity or with level 0.
        for bad in [
            lit(&[&mixed.entities[2]], BRIGHTEST),
            lit(&[&mixed.entities[3]], BRIGHTEST),
            lit(&[&actor(EntityKind::Creature, 9)], BRIGHTEST),
            lit(&[&creature], EntityLight { level: 0, color: 1 }),
        ] {
            assert_eq!(
                encode_world_spatial_entities_snapshot_with_fields(&mixed, LIT, &bad),
                Err(WorldSpatialError::Malformed),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn light_fields_fail_closed_when_zero_over_255_repeated_colorless_or_misplaced() {
        let creature = encode_entity(&actor(EntityKind::Creature, 1), false).expect("creature");
        let npc = encode_entity(&actor(EntityKind::Npc, 2), false).expect("npc");
        let item = encode_entity(&object(EntityKind::GroundItem, 3), false).expect("item");
        for bad in [
            [&creature[..], &[0x58, 0x00]].concat(),       // level 0
            [&creature[..], &[0x58, 0x80, 0x02]].concat(), // level 256
            [&creature[..], &[0x58, 0x01, 0x60, 0x80, 0x02]].concat(), // color 256
            [&creature[..], &[0x58, 0x01, 0x58, 0x01]].concat(), // repeated level
            [&creature[..], &[0x60, 0x01]].concat(),       // color without a level
            [&npc[..], &[0x58, 0x01]].concat(),            // light on an NPC
            [&item[..], &[0x58, 0x01]].concat(),           // light on an object
        ] {
            assert_eq!(
                super::decode_entity(&bad, LIT),
                Err(WorldSpatialError::Malformed),
                "{bad:?}"
            );
        }
        let lit_entry = [&creature[..], &[0x58, 0x01, 0x60, 0xd7, 0x01]].concat();
        assert_eq!(
            super::decode_entity(&lit_entry, LIT).map(|(_, light)| light),
            Ok(Some(EntityLight {
                level: 1,
                color: 215
            }))
        );
        assert_eq!(
            decode_entity(&lit_entry, false),
            Err(WorldSpatialError::Malformed)
        );
        assert_eq!(
            super::decode_entity(&creature, LIT).map(|(_, l)| l),
            Ok(None)
        );
    }
}

#[cfg(test)]
#[path = "world_spatial_entities_fuzz_tests.rs"]
mod fuzz_tests;

#[cfg(test)]
mod health_hidden_tests;
#[cfg(test)]
mod soulpit_icon_tests;

#[cfg(test)]
mod native_object_tests;
