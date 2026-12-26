//! PvP joins the existing exact-actor combat batch and source SQL owners.

use crate::content::QualifiedNativeEntryRoom;
use crate::durability::{
    DurabilityError, character_equipment, pvp_live as storage, spell_item_transaction as item_tx,
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    MovementPositionSnapshot, StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::PlayerBatchPreflight;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::equipped_offence::HitModifiers;
use oteryn_gameplay_durability::durability::native_world_read::{
    NativeWorldReadError, PreparedProjectileMap,
};
use sha2::Digest;
use sqlx::{Postgres, Transaction};

/// What the PvP rule reads from the database for one source and target. A tile is
/// (protection zone, no-PvP zone).
#[derive(Clone)]
pub struct PvpPairFacts {
    pub live: storage::LivePvpFacts,
    pub source_tile: (bool, Option<bool>),
    pub target_tile: (bool, Option<bool>),
}

#[derive(Debug)]
pub enum PvpRefusal {
    Illegal,
    Unavailable(DurabilityError),
}

impl From<item_tx::SpellItemError> for PvpRefusal {
    fn from(error: item_tx::SpellItemError) -> Self {
        match error {
            item_tx::SpellItemError::Durability(error) => Self::Unavailable(error),
            item_tx::SpellItemError::Database(error) => Self::Unavailable(error.into()),
            _ => Self::Illegal,
        }
    }
}

impl From<character_equipment::EquipmentError> for PvpRefusal {
    fn from(error: character_equipment::EquipmentError) -> Self {
        match error {
            character_equipment::EquipmentError::Durability(error) => Self::Unavailable(error),
            character_equipment::EquipmentError::Database(error) => Self::Unavailable(error.into()),
            character_equipment::EquipmentError::Rejected(_) => Self::Illegal,
        }
    }
}

pub struct PreparedPvpTarget {
    pub actors: storage::LivePvpActors,
    pub map: PreparedProjectileMap,
    pub source: (ExactActorRef, GameSessionId),
    pub target: (ExactActorRef, GameSessionId),
    pub positions: (MovementPositionSnapshot, MovementPositionSnapshot),
    pub levels: (u32, u32),
    pub digest: [u8; 32],
}

pub fn pvp_participants(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    source: (ExactActorRef, GameSessionId),
    target: (ExactActorRef, GameSessionId),
) -> Option<(
    (MovementPositionSnapshot, MovementPositionSnapshot),
    (u32, u32),
)> {
    if source.0 == target.0
        || [source.0, target.0].into_iter().any(|actor| {
            states.is_dead(actor)
                || runtime.is_tibiadrome(actor)
                || runtime
                    .actor_staff_visibility(actor)
                    .is_ok_and(|flags| flags.0)
        })
    {
        return None;
    }
    let source_state = states.get(runtime, source.0, source.1)?;
    let target_state = states.get(runtime, target.0, target.1)?;
    let from = runtime.read_actor_position(source.0).ok()?;
    let to = runtime.read_actor_position(target.0).ok()?;
    (target_state.vitals().health != 0
        && oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees(
            from.position(),
            to.position(),
        ))
    .then_some((
        (from, to),
        (
            source_state.character_facts().level,
            target_state.character_facts().level,
        ),
    ))
}

impl PreparedPvpTarget {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        target_actor: ExactActorRef,
    ) -> Option<Self> {
        let (_, target_session, _) = states.actors.iter().find(|(actor, session, _)| {
            *actor == target_actor && states.get(runtime, *actor, *session).is_some()
        })?;
        let target = (target_actor, *target_session);
        let (positions, levels) = pvp_participants(runtime, states, source, target)?;
        Some(Self {
            actors: storage::LivePvpActors::capture(
                runtime, source.0, source.1, target.0, target.1,
            )?,
            map: PreparedProjectileMap::new(room, runtime, objects).ok()?,
            source,
            target,
            positions,
            levels,
            digest: runtime.content_pin().server_artifact_digest(),
        })
    }

    pub fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
    ) -> bool {
        self.map.current_for(room, runtime, objects)
            && self.actors.matches_current(runtime, self.source.1)
            && pvp_participants(runtime, states, self.source, self.target)
                == Some((self.positions, self.levels))
    }

    pub async fn legal_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, PvpRefusal> {
        let facts = self.read_facts(tx, root, authority, room).await?;
        self.judge(facts, modes)
    }

    pub async fn read_facts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<PvpPairFacts, PvpRefusal> {
        let refusal = |error| match error {
            NativeWorldReadError::Items(error) => PvpRefusal::from(error),
            _ => PvpRefusal::Illegal,
        };
        let source_tile = self
            .map
            .read_geometry(tx, authority, room, self.positions.0.position())
            .await
            .map_err(refusal)?
            .ok_or(PvpRefusal::Illegal)?;
        let target_tile = self
            .map
            .read_geometry(tx, authority, room, self.positions.1.position())
            .await
            .map_err(refusal)?
            .ok_or(PvpRefusal::Illegal)?;
        let live = storage::read_prepared_live_pvp(tx, root, authority, &self.actors).await?;
        Ok(PvpPairFacts {
            live,
            source_tile: (
                source_tile.flags().protection_zone,
                source_tile.no_pvp_zone(),
            ),
            target_tile: (
                target_tile.flags().protection_zone,
                target_tile.no_pvp_zone(),
            ),
        })
    }

    pub fn judge(
        &self,
        read: PvpPairFacts,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, PvpRefusal> {
        let PvpPairFacts {
            live: facts,
            source_tile,
            target_tile,
        } = read;
        let a = PvpActor {
            level: self.levels.0,
            in_protection_zone: source_tile.0,
            on_no_pvp_tile: source_tile.1,
            post_login_immune: facts.post_login_immune,
            black_skull: facts.actor_black,
            secure_mode: modes.modes.secure,
            // A newly committed black skull removes Red Fist before its state refresh.
            expert_mode: crate::gameplay_transport::pvp_expert::effective_mode(
                modes.expert,
                facts.actor_black,
            ),
        };
        let t = PvpTarget {
            level: self.levels.1,
            in_protection_zone: target_tile.0,
            on_no_pvp_tile: target_tile.1,
            marked: facts.marked,
        };
        check_pvp_legality(facts.world, &a, &t, &facts.relation)
            .map_err(|_| PvpRefusal::Illegal)?;
        Ok(facts)
    }
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    pub batch: OwnerCombatBatch,
    pub physical: StagedSpellBatch,
    pub player: PlayerBatchPreflight,
    pub target_character: [u8; 16],
    pub digest: [u8; 32],
    pub expired_equipment_of: Option<GameSessionId>,
    pub modifiers: HitModifiers,
    pub impact_position: Option<MovementLocalPosition>,
    pub block:
        Option<oteryn_gameplay_dispatch_core::gameplay_transport::attack::player_block::PvpBlock>,
    pub ordinal: u16,
    pub binding: [u8; 32],
}

impl PendingPvpHit {
    /// The HP the staged hit takes from its target. A mana shield absorbs its own part first.
    pub fn target_health_loss(&self) -> Option<std::num::NonZeroU64> {
        use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
        let effect = self.batch.effects.first()?;
        self.player
            .health_receipt(effect.target, effect.sub_ordinal)?
            .committed_health_loss()
    }
}
