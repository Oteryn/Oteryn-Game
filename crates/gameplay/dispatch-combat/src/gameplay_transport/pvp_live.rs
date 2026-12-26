//! PvP joins the existing exact-actor combat batch and source SQL owners.

#[cfg(any(test, feature = "test-support"))]
pub mod locks;

use crate::durability::character_equipment::{EquipmentAuthority, EquipmentSnapshot};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::foundation::CommandRef;
use oteryn_gameplay_combat_rules::pvp::WorldPvpType;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::{SUMMON_HIT_CONDITION, retryable_pvp};
use std::collections::BTreeSet;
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

/// Crystal's spell wrapper permits a black-skull caster's aggressive spell
/// only when it has positive range and the caster already holds an attack target.
pub async fn skull_allows_spell(
    tx: &mut Transaction<'_, Postgres>,
    authority: &item_tx::SpellItemAuthority,
    spell: &crate::spell::SpellDefinition,
    has_attacked_creature: bool,
) -> bool {
    skull_permits_spell(spell, has_attacked_creature) || black_skull_is_clear(tx, authority).await
}

/// The part of [`skull_allows_spell`] that needs no database read.
pub fn skull_permits_spell(
    spell: &crate::spell::SpellDefinition,
    has_attacked_creature: bool,
) -> bool {
    !spell.aggressive || (spell.range_tiles.is_some_and(|range| range > 0) && has_attacked_creature)
}

/// Whether the caster has no black skull. A failed read counts as a skull.
pub async fn black_skull_is_clear(
    tx: &mut Transaction<'_, Postgres>,
    authority: &item_tx::SpellItemAuthority,
) -> bool {
    matches!(
        storage::read_current_black_skull_in_transaction(tx, authority).await,
        Ok(false)
    )
}

pub const POISON_ARROW_CONDITION: &str = "oteryn:weapon.poison_arrow";

/// Damage over time that a weapon or a creature of a player left on another player.
pub fn is_player_hit(
    provenance: &oteryn_gameplay_foundation::foundation::condition::ConditionProvenance<String>,
) -> bool {
    provenance.source_kind == crate::foundation::ConditionSourceKind::Player
        && [POISON_ARROW_CONDITION, SUMMON_HIT_CONDITION]
            .contains(&provenance.definition_key.as_str())
}

/// The caster's fight modes, and the players its transaction has already read.
#[derive(Clone, Copy)]
pub struct SpellPvp<'a> {
    pub modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    pub reads: &'a PvpPairReads,
}

/// ARCH-SPELL-LOCK-2 §1.5: pairs read in the cast's own transaction before it took the Channel
/// guards. A pair whose players changed since is noted for another round, else read in place.
#[derive(Default)]
pub struct PvpPairReads(pub Vec<(PreparedPvpTarget, PvpPairFacts)>);

impl PvpPairReads {
    /// The players other than the source that stand where the cast can hit.
    pub fn plan(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        hits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Vec<PreparedPvpTarget> {
        states
            .actors
            .iter()
            .filter(|(actor, _, _)| {
                runtime
                    .read_actor_position(*actor)
                    .is_ok_and(|at| hits(at.position()))
            })
            .filter_map(|(actor, _, _)| {
                PreparedPvpTarget::capture(runtime, states, room, objects, source, *actor)
            })
            .collect()
    }

    pub async fn read(
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        planned: Vec<PreparedPvpTarget>,
    ) -> Result<Self, DurabilityError> {
        let mut pairs = Vec::with_capacity(planned.len());
        for target in planned {
            match target.read_facts(tx, root, authority, room).await {
                Ok(facts) => pairs.push((target, facts)),
                // A failed statement ends the transaction; any other refusal is left to the
                // guarded read.
                Err(PvpRefusal::Unavailable(error @ DurabilityError::Database(_))) => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        Ok(Self(pairs))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn legal(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        target: ExactActorRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Option<Result<storage::LivePvpFacts, PvpRefusal>> {
        let (prepared, facts) = self
            .0
            .iter()
            .find(|(prepared, _)| prepared.source == source && prepared.target.0 == target)?;
        prepared
            .current_for(runtime, states, room, objects)
            .then(|| prepared.judge(facts.clone(), modes))
    }
}

pub struct StagedPvpEquipment {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub equipment: EquipmentSnapshot,
    pub charges: Option<CombatCharges>,
}

impl StagedPvpEquipment {
    pub fn matches_runtime(&self, runtime: &ChannelRuntimeV1, target: ExactActorRef) -> bool {
        let binding = runtime.binding();
        self.actor == target
            && self.fence.runtime_scope == binding.runtime_scope()
            && self.fence.scope_ownership_generation == binding.scope_generation()
            && self.equipment.content_digest == runtime.content_pin().server_artifact_digest()
            && runtime
                .bound_attacker_lease(target, self.fence.game_session_id)
                .is_ok_and(|lease| {
                    lease.generation() == self.fence.character_lease_generation
                        && lease.character_id().as_bytes() == self.fence.character_id.as_bytes()
                })
    }
}

pub struct PvpSwingTarget<'a> {
    pub black: bool,
    /// The attacker's fence of the read. The hit's transaction proves it again.
    pub fence: CurrentCharacterItemFence,
    pub equipment: &'a StagedPvpEquipment,
}

impl PvpSwingTarget<'_> {
    pub fn charges(&self) -> Option<&CombatCharges> {
        self.equipment.charges.as_ref()
    }
}

pub struct PvpSwingProtection<'h, 'a> {
    pub leech: Option<&'h crate::spell::delayed_execution::SpellLeechTarget>,
    pub target: PvpSwingTarget<'a>,
    pub spends: BTreeSet<[u8; 16]>,
    pub block:
        Option<oteryn_gameplay_dispatch_core::gameplay_transport::attack::player_block::PvpBlock>,
}

/// What the transaction of a staged hit reads besides the hit itself.
pub struct PvpSwingWrite<'a> {
    pub target: PvpSwingTarget<'a>,
    pub spends: BTreeSet<[u8; 16]>,
    pub modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    pub player: (ExactActorRef, GameSessionId),
    pub effect_ordinal: u16,
}

/// See [`ComposedFreshAdmission::pvp_swing_copies`].
#[must_use]
pub struct HitCopies<'a> {
    pub _written: [oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Writing<'a>; 2],
    /// The list of the target, which knows the charges of worn items too.
    pub carried: Option<(
        &'a oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal,
        crate::domain::CharacterId,
    )>,
}

impl HitCopies<'_> {
    pub fn forget_carried(&self) {
        if let Some((journal, target)) = self.carried {
            journal.forget_carried(target);
        }
    }
}

impl Drop for HitCopies<'_> {
    /// A read that began before the hit was settled may have found the charges as they were.
    fn drop(&mut self) {
        self.forget_carried();
    }
}

/// The other player that a target selection names, if it names one.
pub fn selected_player(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    named: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<ExactActorRef> {
    runtime
        .visible_players_and_npcs()
        .players
        .iter()
        .find(|player| {
            player.actor.placement_identity() == named.identity
                && player.generation == named.generation
        })
        .map(|player| player.actor)
        .filter(|player| *player != actor)
}

pub fn selection_refusal(
    error: &DurabilityError,
) -> oteryn_protocol_oteryn::refusal_detail::RefusalDetail {
    if retryable_pvp(error) {
        oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy
    } else {
        crate::gameplay_transport::pvp_expert::root_refusal(error)
    }
}

/// The window owns the hit from here: dropping it parks the hit in the lane.
pub fn open_pvp_window(
    permit: &mut SpellLanePermit,
    hit: PendingPvpHit,
) -> SpellCommitWindow<'_, PendingPvpHit> {
    permit.open_commit_window(hit, park)
}

pub fn park(hit: PendingPvpHit) -> Box<dyn std::any::Any + Send> {
    Box::new(
        crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::Pvp(
            Box::new(hit),
        ),
    )
}

/// For a legal hit, both actors receive logout locks. A war also PZ-locks
/// both actors, including when the caster is retaliating.
pub fn harm_locks(
    facts: &storage::LivePvpFacts,
    (source, source_session): (ExactActorRef, GameSessionId),
    (target, target_session): (ExactActorRef, GameSessionId),
) -> [(ExactActorRef, GameSessionId, bool); 2] {
    // legal_player refuses same-party harm before any of these writers.
    // Guild war and Retro Open harm both lock both sides.
    let both = facts.relation.war_between || facts.world == WorldPvpType::RetroOpen;
    [
        (
            source,
            source_session,
            both || !facts.relation.target_aggressor_of_actor,
        ),
        (target, target_session, both),
    ]
}

/// A spend is sealed to the defender's equipment owner in this physical
/// transaction. The native writer uses it only after admitting a new cast.
pub struct SpellChargeWrite {
    pub authority: EquipmentAuthority,
    pub charges: CombatCharges,
    pub items: BTreeSet<[u8; 16]>,
    pub hit: (CommandRef, u16, [u8; 32]),
    pub session: GameSessionId,
}

impl SpellChargeWrite {
    pub async fn apply(
        self,
        tx: &mut crate::durability::item_mint_audit::Type2Transaction<'_>,
        digest: [u8; 32],
    ) -> Result<Option<GameSessionId>, DurabilityError> {
        let retired = self
            .charges
            .spend(tx, &self.authority, self.hit, digest, &self.items)
            .await?;
        Ok(retired.then_some(self.session))
    }
}

/// One harmed player of a cast, decided under the Channel guards. [`write_spell_harm`] writes it.
pub struct SpellHarm {
    pub facts: storage::LivePvpFacts,
    pub ordinal: u16,
    pub binding: [u8; 32],
    pub damage: u32,
    pub paralysis: bool,
    pub target: ExactActorRef,
    pub target_session: GameSessionId,
    /// RUSE dodged the hit, so the target's gear spends no charge.
    pub dodged: bool,
}

#[cfg(any(test, feature = "test-support"))]
pub mod faults {
    use std::cell::RefCell;
    use tokio::sync::oneshot;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Point {
        ImpactHolderBusy,
        FreshImpactBusy,
        SwingHolderBusy,
        BeforeCommit,
        AfterCommit,
        RecoveryRuntimeWait,
    }
    thread_local! {
        static ARMED: RefCell<Option<(Point, oneshot::Sender<()>)>> = const { RefCell::new(None) };
    }
    pub fn arm(point: Point) -> oneshot::Receiver<()> {
        let (sender, receiver) = oneshot::channel();
        ARMED.with_borrow_mut(|armed| {
            assert!(armed.is_none(), "previous PvP fault was never consumed");
            *armed = Some((point, sender));
        });
        receiver
    }
    pub fn take(point: Point) -> bool {
        ARMED.with_borrow_mut(|armed| {
            if let Some((_, sender)) = armed.take_if(|(pending, _)| *pending == point) {
                eprintln!("PVP_FAULT consumed={point:?}");
                let _ = sender.send(());
                true
            } else {
                false
            }
        })
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EquipmentCheckpoint {
        Selection,
        SelectionRead,
        DrainStaged,
        PreSwing,
        Impact,
        Commit,
    }

    type Pause = (
        EquipmentCheckpoint,
        oneshot::Sender<()>,
        oneshot::Receiver<()>,
    );

    thread_local! {
        static EQUIPMENT_PAUSE: RefCell<Option<Pause>> = const { RefCell::new(None) };
    }

    pub fn pause_equipment(
        checkpoint: EquipmentCheckpoint,
    ) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached, arrived) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        EQUIPMENT_PAUSE.with_borrow_mut(|pause| {
            assert!(
                pause.is_none(),
                "previous equipment checkpoint was never consumed"
            );
            *pause = Some((checkpoint, reached, paused));
        });
        (arrived, resume)
    }

    pub async fn equipment_read(checkpoint: EquipmentCheckpoint) {
        let pause = EQUIPMENT_PAUSE
            .with_borrow_mut(|pause| pause.take_if(|(pending, _, _)| *pending == checkpoint));
        if let Some((_, reached, paused)) = pause {
            let _ = reached.send(());
            let _ = paused.await;
        }
    }

    #[test]
    fn pvp_live_fault_notification_requires_the_exact_point() {
        let mut consumed = arm(Point::BeforeCommit);
        assert_eq!(
            consumed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(!take(Point::AfterCommit));
        assert_eq!(
            consumed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(take(Point::BeforeCommit));
        assert_eq!(consumed.try_recv(), Ok(()));
        assert!(!take(Point::BeforeCommit));
    }
}
