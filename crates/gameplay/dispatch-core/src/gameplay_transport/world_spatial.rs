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

/// The health percentage every client shows (Crystal protocolgame.cpp: the ceiling, at most 100):
/// a living actor never shows 0. `None` without a maximum.
pub fn shown_health_percent(current: i64, maximum: i64) -> Option<u8> {
    let maximum = u128::try_from(maximum)
        .ok()
        .filter(|maximum| *maximum > 0)?;
    let current = u128::try_from(current).unwrap_or(0);
    u8::try_from((current * 100).div_ceil(maximum).min(100)).ok()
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

#[cfg(test)]
mod health_percent_tests {
    use super::shown_health_percent;

    #[test]
    fn a_living_health_percentage_rounds_up_and_stops_at_a_hundred() {
        for (current, maximum, shown) in [
            (2, 3, Some(67)),
            (1, 100_000, Some(1)),
            (999, 1_000, Some(100)),
            (50, 100, Some(50)),
            (120, 100, Some(100)),
            (i64::MAX, i64::MAX, Some(100)),
            (0, 100, Some(0)),
            (-5, 100, Some(0)),
            (5, 0, None),
        ] {
            assert_eq!(shown_health_percent(current, maximum), shown);
        }
    }
}
