//! A shot without a holder pass (channel memory save design 8.3).
//!
//! The arrow or bolt is a unit of the quiver copy that the weapon was read from, and the Ground
//! under the shot is the copy that monster turns decide from. The shot hits in the turn that
//! rechecked it; its unit is one entry of the list of the Channel, recorded in that same turn.
//!
//! What memory does not hold is read as before, and a unit that the list does not take is paid by
//! its transaction before the shot hits: a throwing weapon, ammunition in the ammunition slot, a
//! shot during a stored command of the shooter, and every shot while the list is off.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::spell_items_abi::SpellItemOperation;
use crate::durability::{DurabilityError, spell_item_transaction as items};
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::native_combat_cast::{OUTSIDE_MAP, tile_flags};
use crate::gameplay_transport::attack::ranged::{
    MISS_OFFSETS, ShotImpact, StagedShot, missile_can_land,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::SelectedSwing;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::swing_draw;
use oteryn_gameplay_durability::durability::native_world_read::{
    NativeWorldReadError, source_sight_steps,
};
use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use sha2::Digest;

/// Where a shot finds the tiles it crosses and strikes.
pub enum ShotReads<'a, 'c> {
    Stored {
        tx: &'a mut sqlx::Transaction<'c, sqlx::Postgres>,
        authority: &'a items::SpellItemAuthority,
    },
    Kept(&'a MonsterTurnFacts),
}

/// The items and the impact of a shot.
pub type DecidedShot = (Vec<SpellItemOperation>, ShotImpact);

impl StagedShot {
    /// One tile and whether its static map fact alone blocks. Absent for a tile whose facts are
    /// missing. An error in memory means the stored rows decide.
    pub async fn tile(
        &self,
        reads: &mut ShotReads<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<Option<(TileFlags, bool)>, DurabilityError> {
        match reads {
            ShotReads::Stored { tx, authority } => {
                self.stored_tile(tx, authority, room, position).await
            }
            ShotReads::Kept(facts) => match self.map.kept_tile(room, facts, position) {
                Ok(None) => Ok(Some((OUTSIDE_MAP, false))),
                Ok(Some(tile)) => Ok(Some(tile_flags(tile))),
                Err(
                    NativeWorldReadError::MissingTileMetadata
                    | NativeWorldReadError::MissingDynamicProjectileFlags,
                ) => Ok(None),
                Err(_) => Err(DurabilityError::Unavailable),
            },
        }
    }

    /// Whether nothing between `from` and `to` stops a missile.
    pub async fn crosses(
        &self,
        reads: &mut ShotReads<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> Result<bool, DurabilityError> {
        for (cell, exempt) in
            source_sight_steps(from, to).map_err(|_| DurabilityError::Unavailable)?
        {
            if !exempt
                && self
                    .tile(reads, room, cell)
                    .await?
                    .is_none_or(|(tile, _)| tile.projectile)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the shooter sees the target.
    pub async fn reaches(
        &self,
        reads: &mut ShotReads<'_, '_>,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<bool, DurabilityError> {
        self.crosses(reads, room, self.from.position(), self.to.position())
            .await
    }

    /// Where an area shot lands: on its target, or on a tile beside it that a missed one picks.
    pub async fn landing(
        &self,
        reads: &mut ShotReads<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        root: &GameplayDecisionRoot,
        (actor, selected, hit): (ExactActorRef, &SelectedSwing, bool),
    ) -> Result<MovementLocalPosition, DurabilityError> {
        let (from, to) = (self.from.position(), self.to.position());
        if hit || from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= 1 {
            return Ok(to);
        }
        let mut landings = Vec::new();
        for (dx, dy) in MISS_OFFSETS {
            let (Some(x), Some(y)) = (to.x.checked_add(dx), to.y.checked_add(dy)) else {
                continue;
            };
            let candidate = MovementLocalPosition { x, y, ..to };
            if missile_can_land(self.tile(reads, room, candidate).await?) {
                landings.push(candidate);
            }
        }
        if landings.is_empty() {
            return Ok(to);
        }
        swing_draw(
            root,
            actor,
            selected.swing.lineage,
            selected.ordinal,
            b"miss-tile",
            "attack.miss-tile",
            0,
            landings.len() as i64 - 1,
        )
        .and_then(|index| usize::try_from(index).ok())
        .and_then(|pick| landings.get(pick).copied())
        .ok_or(DurabilityError::Unavailable)
    }

    /// What the shot strikes. The black skull of the shooter is the caller's to refuse.
    pub async fn strikes(
        &self,
        reads: &mut ShotReads<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        actor: ExactActorRef,
        selected: &SelectedSwing,
    ) -> Result<ShotImpact, DurabilityError> {
        let Some((arrow, hit)) = self.area else {
            return Ok(ShotImpact::Ordinary);
        };
        let root = GameplayDecisionRoot::from_bytes(content.source_digest());
        let center = self
            .landing(reads, room, &root, (actor, selected, hit))
            .await?;
        // Crystal AreaCombat::getList evaluates sight from the cell
        // immediately toward the caster from the impact center.
        let from = self.from.position();
        let (dx, dy) = (from.x - center.x, from.y - center.y);
        let sight_origin = MovementLocalPosition {
            x: center.x + if dx.abs() >= dy.abs() { dx.signum() } else { 0 },
            y: center.y + if dy.abs() >= dx.abs() { dy.signum() } else { 0 },
            ..center
        };
        let mut targets = Vec::new();
        for &(target, at) in &self.candidates {
            if center.x.abs_diff(at.x).max(center.y.abs_diff(at.y)) > arrow.radius()
                || !arrow.affects(center, at)
            {
                continue;
            }
            let open = self.tile(reads, room, at).await?.is_some_and(|(tile, _)| {
                tile.present && !tile.projectile && !tile.protection && !tile.floor_change
            });
            if open && self.crosses(reads, room, sight_origin, at).await? {
                targets.push(target);
            }
        }
        Ok(ShotImpact::Area(targets))
    }
}
