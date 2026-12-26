//! What a creature's field cast reads from its owner: the live runtime under its
//! guard, or a copy taken when the monster cast it. The copy lets the durable
//! write run after the monster turn, when no runtime guard is held.
use super::{CreatureGroundCause, ProfileAbilityProposal, Result, ScheduledCreatureSourceItems};
use crate::content::{CompiledFirstProductionContent, QualifiedNativeEntryRoom};
use crate::content::{
    ProjectV2AbilityEffect, ProjectV2AuthoringProfileData, ProjectV2InlineEffectOperation,
    ProjectV2RemoveItemsSelection, native_gameplay::NativeGameplayState,
};
use crate::durability::native_world_items::TileReadPin;
use crate::durability::native_world_read::{
    NativeWorldObjectRead, NativeWorldReadError, probe_creature_source_tile_in_transaction, tile,
};
use crate::durability::spell_item_transaction::{SpellItemError, SpellItemScopeAuthority};
use crate::durability::spell_items_abi::SpellGroundTarget;
use crate::foundation::{
    ChannelRuntimeV1, MovementLocalPosition, MovementPositionSnapshot, RuntimeWorkStamp,
    ScopeRuntimeFence,
};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;

type Tile = (i32, i32, i16);

/// The widest Drome field removal.
const DROME_RADIUS: i32 = 5;
/// The square a destroy selects from.
const DESTROY_RADIUS: i32 = 2;

fn square(
    origin: MovementLocalPosition,
    radius: i32,
) -> impl Iterator<Item = MovementLocalPosition> {
    (-radius..=radius).flat_map(move |dx| {
        (-radius..=radius).filter_map(move |dy| {
            Some(MovementLocalPosition {
                x: origin.x.checked_add(dx)?,
                y: origin.y.checked_add(dy)?,
                floor: origin.floor,
            })
        })
    })
}

/// Tiles of the destroy square that any actor, seen or not, stands on or reserves.
fn occupied_around(
    runtime: &ChannelRuntimeV1,
    proposal: &ProfileAbilityProposal,
) -> Result<BTreeSet<Tile>> {
    let origin = runtime
        .read_actor_position(proposal.issuer)
        .map_err(|_| SpellItemError::Rejected("Destroy current caster"))?
        .position();
    let mut occupied = runtime
        .positioned_actors_around(square(origin, DESTROY_RADIUS).map(key), false)
        .map_err(|_| SpellItemError::Rejected("Destroy current actor census"))?
        .iter()
        .map(|(_, snapshot, _)| key(snapshot.position()))
        .collect::<BTreeSet<_>>();
    for at in square(origin, DESTROY_RADIUS) {
        if runtime
            .position_occupied_by_other(proposal.issuer, at)
            .map_err(|_| {
                SpellItemError::Rejected("Destroy occupied or unknown reserved actor layer")
            })?
        {
            occupied.insert(key(at));
        }
    }
    let near = square(origin, DESTROY_RADIUS).map(key).collect();
    Ok(occupied.intersection(&near).copied().collect())
}

fn key(at: MovementLocalPosition) -> Tile {
    (at.x, at.y, at.floor)
}

fn positions(
    runtime: &ChannelRuntimeV1,
    proposal: &ProfileAbilityProposal,
) -> Result<(MovementPositionSnapshot, MovementPositionSnapshot)> {
    Ok((
        runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| SpellItemError::Rejected("Creature current position"))?,
        runtime
            .read_actor_position(proposal.target)
            .map_err(|_| SpellItemError::Rejected("Creature target position"))?,
    ))
}

/// Static flags of one tile, as the field rules read them.
#[derive(Clone, Copy)]
pub(super) struct CastTile {
    pub(super) ground_present: bool,
    pub(super) block_solid: bool,
    pub(super) block_projectile: bool,
    pub(super) floor_change: bool,
    pub(super) protection_zone: bool,
    /// Known ground without a static top item, so the durable stack is whole.
    pub(super) plain_stack: bool,
}

impl CastTile {
    fn read(tile: &crate::content::QualifiedSpellTile) -> Self {
        let flags = tile.flags();
        Self {
            ground_present: tile.ground_present(),
            block_solid: flags.block_solid,
            block_projectile: flags.block_projectile,
            floor_change: flags.floor_change,
            protection_zone: flags.protection_zone,
            plain_stack: tile.source_step().is_some() && tile.top_source_ids().is_empty(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CastTileRefusal {
    /// No qualified metadata: known air, or a tile outside the capture.
    Missing,
    Refused,
}

/// One cast, copied under the runtime guard when the turn that cast it ended.
/// It is DATA: the write that applies it proves scope and generation again.
pub struct CapturedCreatureCast {
    cause: CreatureGroundCause,
    creature: crate::content::ProjectV2DefinitionRef,
    proposal: ProfileAbilityProposal,
    source: MovementPositionSnapshot,
    target: MovementPositionSnapshot,
    pin: TileReadPin,
    drome: bool,
    same_drome_run: bool,
    drome_tiles: BTreeSet<Tile>,
    occupied: BTreeSet<Tile>,
}

impl std::fmt::Debug for CapturedCreatureCast {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CapturedCreatureCast")
            .field("occurrence", &self.cause.occurrence)
            .finish_non_exhaustive()
    }
}

impl CapturedCreatureCast {
    /// `None` when the room reads mutable placements: such a tile needs the live
    /// owner, so that cast keeps the write under the guard.
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        scheduled: ScheduledCreatureSourceItems,
    ) -> Result<Option<Self>> {
        if room.source_world().is_some()
            || !matches!(
                room.movement_cells().index(),
                crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
            )
        {
            return Ok(None);
        }
        let ScheduledCreatureSourceItems {
            creature, proposal, ..
        } = scheduled;
        let cause = CreatureGroundCause::from_current_native_proposal(
            runtime,
            fence,
            stamp,
            room.compiled(),
            native,
            &creature,
            &proposal,
        )?;
        let (source, target) = positions(runtime, &proposal)?;
        let drome = runtime.is_tibiadrome(proposal.issuer);
        let same_drome_run = drome && runtime.same_tibiadrome_run(proposal.issuer, proposal.target);
        let mut drome_tiles = BTreeSet::new();
        if same_drome_run {
            drome_tiles.extend(
                square(source.position(), DROME_RADIUS)
                    .filter(|at| {
                        runtime.tibiadrome_field_tile(proposal.issuer, proposal.target, *at)
                    })
                    .map(key),
            );
        }
        let occupied = if destroys_top_item(native, &creature, &proposal) {
            occupied_around(runtime, &proposal)?
        } else {
            BTreeSet::new()
        };
        Ok(Some(Self {
            cause,
            creature,
            proposal,
            source,
            target,
            pin: runtime.content_pin().into(),
            drome,
            same_drome_run,
            drome_tiles,
            occupied,
        }))
    }

    pub(super) fn cause(&self) -> &CreatureGroundCause {
        &self.cause
    }

    pub(super) fn parts(
        &self,
    ) -> (
        &crate::content::ProjectV2DefinitionRef,
        &ProfileAbilityProposal,
    ) {
        (&self.creature, &self.proposal)
    }
}

fn destroys_top_item(
    native: &NativeGameplayState,
    creature: &crate::content::ProjectV2DefinitionRef,
    proposal: &ProfileAbilityProposal,
) -> bool {
    native
        .source_item_ability(creature, &proposal.ability)
        .is_some_and(|body| {
            matches!(&body.data, ProjectV2AuthoringProfileData::Ability(ability)
                if ability.details.as_ref().is_some_and(|details| details.effects.iter().any(
                    |effect| matches!(effect, ProjectV2AbilityEffect::Inline(effect)
                        if matches!(&effect.operation,
                            ProjectV2InlineEffectOperation::RemoveItems { selection, .. }
                                if *selection == ProjectV2RemoveItemsSelection::TopItemFirstTile)))))
        })
}

/// The live owner under its guard, with the stamp of its current work.
pub(super) struct LiveCastOwner<'a, O: ?Sized> {
    pub(super) runtime: &'a ChannelRuntimeV1,
    pub(super) fence: &'a ScopeRuntimeFence,
    pub(super) stamp: RuntimeWorkStamp,
    pub(super) objects: &'a O,
}

/// A captured cast has no live objects to borrow.
pub(super) enum NoLocalObjects {}

impl NativeWorldObjectRead for NoLocalObjects {
    type Error = std::convert::Infallible;
    fn qualify_entry(
        &self,
        _: &QualifiedNativeEntryRoom,
        _: &ChannelRuntimeV1,
    ) -> std::result::Result<bool, Self::Error> {
        match *self {}
    }
    fn blocks_movement(&self, _: MovementLocalPosition) -> bool {
        match *self {}
    }
    fn blocking_cells(&self) -> &BTreeSet<crate::content::LogicalCell> {
        match *self {}
    }
}

pub(super) enum CastOwner<'a, O: ?Sized> {
    Live(LiveCastOwner<'a, O>),
    Captured(&'a CapturedCreatureCast),
}

impl<O: NativeWorldObjectRead + Sync + ?Sized> CastOwner<'_, O> {
    /// The cause is still the one this write began with. A captured cast already
    /// happened; its transaction fences the scope and generation instead.
    pub(super) fn check(
        &self,
        compiled: &CompiledFirstProductionContent,
        native: &NativeGameplayState,
        creature: &crate::content::ProjectV2DefinitionRef,
        proposal: &ProfileAbilityProposal,
        cause: &CreatureGroundCause,
    ) -> Result<()> {
        let unchanged = match self {
            Self::Live(live) => {
                CreatureGroundCause::from_current_native_proposal(
                    live.runtime,
                    live.fence,
                    live.stamp,
                    compiled,
                    native,
                    creature,
                    proposal,
                )? == *cause
            }
            Self::Captured(cast) => {
                cast.cause == *cause
                    && native.source_digest() == cause.content
                    && compiled.server_digest() == cause.content
            }
        };
        if unchanged {
            Ok(())
        } else {
            Err(SpellItemError::Rejected(
                "Creature source current cause changed",
            ))
        }
    }

    pub(super) fn pins(
        &self,
        room: &QualifiedNativeEntryRoom,
        compiled: &CompiledFirstProductionContent,
        native: &NativeGameplayState,
        cause: &CreatureGroundCause,
    ) -> bool {
        let (content, map, frame) = match self {
            Self::Live(live) => {
                let pin = live.runtime.content_pin();
                (
                    pin.server_artifact_digest(),
                    pin.map_revision_digest(),
                    pin.frame_binding_digest(),
                )
            }
            Self::Captured(_) => (
                cause.content,
                room.map_revision_digest(),
                room.frame_binding().digest(),
            ),
        };
        native.source_digest() == content
            && compiled.server_digest() == content
            && cause.map == map
            && cause.frame == frame
    }

    /// Caster and target where the cast happened.
    pub(super) fn positions(
        &self,
        proposal: &ProfileAbilityProposal,
    ) -> Result<(MovementPositionSnapshot, MovementPositionSnapshot)> {
        match self {
            Self::Live(live) => positions(live.runtime, proposal),
            Self::Captured(cast) => Ok((cast.source, cast.target)),
        }
    }

    pub(super) fn address(
        &self,
        room: &QualifiedNativeEntryRoom,
        at: MovementLocalPosition,
    ) -> Result<SpellGroundTarget> {
        match self {
            Self::Live(live) => SpellGroundTarget::for_native_tile_read(room, live.runtime, at),
            Self::Captured(cast) => SpellGroundTarget::for_captured_tile_read(room, cast.pin, at),
        }
        .map_err(SpellItemError::Rejected)
    }

    /// `None` is known air.
    pub(super) async fn probe(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemScopeAuthority,
        room: &QualifiedNativeEntryRoom,
        at: MovementLocalPosition,
    ) -> std::result::Result<Option<CastTile>, CastTileRefusal> {
        match self {
            Self::Live(live) => probe_creature_source_tile_in_transaction(
                tx,
                authority,
                room,
                live.runtime,
                live.objects,
                at,
            )
            .await
            .map(|tile| tile.map(|tile| CastTile::read(tile.qualified_tile())))
            .map_err(refusal),
            // A bundle World's static tiles are immutable and need no owner.
            Self::Captured(cast) => {
                if authority.runtime_scope() != cast.cause.scope
                    || authority.generation() != cast.cause.scope_generation
                {
                    return Err(CastTileRefusal::Refused);
                }
                tile::<std::convert::Infallible>(room, at)
                    .map(|tile| tile.map(|tile| CastTile::read(&tile)))
                    .map_err(refusal)
            }
        }
    }

    pub(super) async fn tile(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemScopeAuthority,
        room: &QualifiedNativeEntryRoom,
        at: MovementLocalPosition,
    ) -> std::result::Result<CastTile, CastTileRefusal> {
        self.probe(tx, authority, room, at)
            .await?
            .ok_or(CastTileRefusal::Missing)
    }

    pub(super) fn drome(&self, proposal: &ProfileAbilityProposal) -> bool {
        match self {
            Self::Live(live) => live.runtime.is_tibiadrome(proposal.issuer),
            Self::Captured(cast) => cast.drome,
        }
    }

    pub(super) fn same_drome_run(&self, proposal: &ProfileAbilityProposal) -> bool {
        match self {
            Self::Live(live) => live
                .runtime
                .same_tibiadrome_run(proposal.issuer, proposal.target),
            Self::Captured(cast) => cast.same_drome_run,
        }
    }

    pub(super) fn drome_tile(
        &self,
        proposal: &ProfileAbilityProposal,
        at: MovementLocalPosition,
    ) -> bool {
        match self {
            Self::Live(live) => {
                live.runtime
                    .tibiadrome_field_tile(proposal.issuer, proposal.target, at)
            }
            Self::Captured(cast) => cast.drome_tiles.contains(&key(at)),
        }
    }

    /// Tiles of the destroy square that hold an actor.
    pub(super) fn occupied(
        &self,
        proposal: &ProfileAbilityProposal,
    ) -> Result<std::borrow::Cow<'_, BTreeSet<Tile>>> {
        Ok(match self {
            Self::Live(live) => std::borrow::Cow::Owned(occupied_around(live.runtime, proposal)?),
            Self::Captured(cast) => std::borrow::Cow::Borrowed(&cast.occupied),
        })
    }
}

fn refusal<E>(error: NativeWorldReadError<E>) -> CastTileRefusal {
    match error {
        NativeWorldReadError::MissingTileMetadata => CastTileRefusal::Missing,
        _ => CastTileRefusal::Refused,
    }
}
