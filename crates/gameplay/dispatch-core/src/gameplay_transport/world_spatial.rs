//! Core part of `gameplay_transport::world_spatial`, moved unchanged from `oteryn-gameplay-dispatch`.

pub use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
pub use oteryn_protocol_oteryn::world_spatial::*;
pub use oteryn_protocol_oteryn::world_spatial_entities::*;

/// VIS-3: the kind of one Channel entity, as the Channel owner reads it.
///
/// MAP-ITEM-REF-1: a corpse is shown only once its corpse Item is bound and its definition maps
/// to an `item_definition_ref` of the session's generation; it is a D85 object of one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibleKind {
    Player,
    Creature,
    /// Retain the last wire incarnation, at no health, while its corpse settles.
    PendingDeath,
    /// NPC-RT-1: a placed NPC actor (NPC-BEHAVIOUR-0 §3.1). It has no health; the wire always
    /// carries 100 for it.
    Npc,
    /// A current House Hireling resolved by the existing scoped NPC slot owner.
    /// It uses the existing wire NPC kind and the existing appearance dictionary.
    Hireling,
    Corpse {
        item_definition_ref: std::num::NonZeroU32,
        native_appearance_id: Option<std::num::NonZeroU16>,
    },
    /// An immovable Source-owned volatile Item, never a durable corpse.
    GroundItem {
        item_definition_ref: std::num::NonZeroU32,
    },
}

/// VIS-3: one entity of the session's Channel, before the interest query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelEntity {
    pub source_icons: NativeCreatureIcons,
    pub motion: Option<oteryn_protocol_oteryn::actor_motion::ActorMotion>,
    pub display_name: Option<EntityDisplayName>,
    pub health_percent: u8,
    pub direction: StepDirection,
    pub kind: VisibleKind,
    pub identity: [u8; ENTITY_IDENTITY_BYTES],
    /// The actor generation.
    pub generation: u64,
    pub position: ActorPosition,
    /// The position revision: a changed revision is an update.
    pub revision: u64,
}

/// VIS-3: every entity of the session's Channel and the observer's identity among them, read in
/// one Channel-owner work item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEntities {
    pub content_generation: [u8; 32],
    pub observer: [u8; ENTITY_IDENTITY_BYTES],
    pub entities: Vec<ChannelEntity>,
    /// CLOCK-1 (§11.4): the light of each lit player and creature, by identity, in the same read.
    pub lights: EntityLights,
    /// The owner time of the read in milliseconds; it paces `light` updates.
    pub observed_at_ms: u64,
}

/// Where any placed actor looks. The combat reader leaves NPCs out, so this asks the Movement
/// reader: an NPC faces the way it last stepped, like everybody else.
pub fn shown_direction(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
) -> StepDirection {
    use crate::foundation::MovementFacing;
    match runtime
        .read_movement_actor_position(actor)
        .ok()
        .and_then(|at| at.facing())
    {
        Some(MovementFacing::North) => StepDirection::North,
        Some(MovementFacing::East) => StepDirection::East,
        Some(MovementFacing::West) => StepDirection::West,
        Some(MovementFacing::South) | None => StepDirection::South,
    }
}
