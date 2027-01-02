//! Mirror of `gameplay_transport::rune_use_bridge` in `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityError;
use crate::durability::item_transfer::ItemTransferError;
use crate::durability::item_use::ItemUseError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::SpellDefinition;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{EarnedNotice, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_spell_rules::dispatch_plans::rune_use::{
    direct_rune, player_support_rune, selects_player_for_damage,
};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget, SpellTargetPosition};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU32;
pub mod from_memory;
pub mod replay;
pub mod revision;

/// More columns and rows than the view rule of [`super::attack::sees`] reaches.
pub const RUNE_VIEW_REACH: u16 = 32;

/// A USE without any target beside the item itself.
pub const fn is_plain(intent: &UseIntent) -> bool {
    intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
}

/// Repeats a read of a rune use while the holder is busy, within the deadline of the command.
/// Each read keeps its own turn, so a busy one does not start the reads before it again. A busy
/// holder that outlasts the deadline parks the command: nothing was issued, so no refusal of the
/// rune is true. Any other failure is recorded as a failed read.
pub async fn read_while_busy<T, E>(
    root: &crate::durability::DurabilityRoot,
    failure: impl Fn(E) -> Option<DurabilityError>,
    mut read: impl AsyncFnMut() -> Result<T, E>,
) -> Option<T> {
    let budget =
        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_item_command(
            root,
        );
    loop {
        let busy = match read().await {
            Ok(value) => return Some(value),
            Err(error) => failure(error).as_ref().and_then(
                oteryn_gameplay_dispatch_core::gameplay_transport::repeatable_read_refusal,
            ),
        };
        let Some(busy) = busy else {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
            return None;
        };
        if !budget
            .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
            .await
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
            return None;
        }
    }
}

pub fn backpack_failure(error: ItemTransferError) -> Option<DurabilityError> {
    match error {
        ItemTransferError::Unavailable(error) => Some(error),
        _ => None,
    }
}

pub fn inventory_failure(error: ItemUseError) -> Option<DurabilityError> {
    match error {
        ItemUseError::Unavailable(error) => Some(error),
        _ => None,
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneRouting {
    additional_carriers: [u32; 4],
    without_field_capability: [u32; 9],
    chameleon: u32,
    intense_healing: u32,
    paralyze: u32,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static RUNES: std::sync::LazyLock<RuneRouting> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/abilities/rune-routing.json"
    ))
    .expect("invalid embedded rune-routing")
});

#[test]
fn loads_rune_routing() {
    assert!(
        RUNES
            .additional_carriers
            .iter()
            .all(|id| RUNES.without_field_capability.contains(id))
            && RUNES
                .without_field_capability
                .contains(&RUNES.intense_healing)
    );
}
/// The rune spell of a carried item that this bridge casts.
pub fn rune_of<'a>(
    spells: &'a crate::spell::SpellBook,
    native: &crate::content::native_gameplay::NativeGameplayState,
    definition: &crate::durability::item_mint::TypedDefinitionRef,
    plain_use: bool,
) -> Option<&'a SpellDefinition> {
    native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .and_then(|p| p.record().production_binding.external_id.parse().ok())
        .and_then(|id| spells.rune(id))
        .filter(|s| {
            (direct_rune(s) && !(plain_use && player_support_rune(s)))
                || matches!(
                    s.carrier,
                    crate::spell::Carrier::Rune {
                        item,
                        ..
                    }
                if RUNES.additional_carriers.contains(&item))
        })
}

/// A rune that only a client with the field runes capability may use.
pub fn needs_field_runes(spell: &SpellDefinition) -> bool {
    !player_support_rune(spell)
        && !selects_player_for_damage(spell)
        && !matches!(
            spell.carrier,
            crate::spell::Carrier::Rune {
                item,
                ..
            }
        if RUNES.without_field_capability.contains(&item))
}

/// What the live state of the caster refuses before a fresh rune looks for its target.
pub fn caster_refusal(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    state: &crate::spell::cast::PlayerSpellState,
    spell: &SpellDefinition,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> Option<UseDisposition> {
    if let Some(gate) = crate::gameplay_transport::actor_spell::cast_condition_gate(
        runtime, actor, session, state, spell, now,
    ) {
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=rune_use_condition_gated gate={}",
            gate.key()
        ));
        return Some(UseDisposition::RequirementNotMet);
    }
    (spell.aggressive
        && state
            .cooldowns
            .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
            .is_some_and(|until| now < until))
    .then_some(UseDisposition::Exhausted)
}

pub fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        committed: None,
        earned: EarnedNotice::NoneEarned,
        reward_granted: None,
        gate_message_id: None,
        potion_utterance: None,
        refusal_detail: None,
    }
}

#[derive(Debug)]
pub struct RuneTargetRefusal {
    pub disposition: UseDisposition,
    pub detail: Option<RefusalDetail>,
}

impl From<UseDisposition> for RuneTargetRefusal {
    fn from(disposition: UseDisposition) -> Self {
        Self {
            disposition,
            detail: None,
        }
    }
}

pub fn target(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    spell: &SpellDefinition,
    original: UseIntent,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    frame: oteryn_gameplay_dispatch_core::gameplay_transport::wire_position::WirePositionFrame,
    visible_actor: impl Fn(ExactActorRef) -> bool,
) -> Result<(SpellTarget, LegacyRuneUse), RuneTargetRefusal> {
    // docs/reference/spells/utility-runes-2026-10-29.md:10: a creature
    // target must not turn into the movable item underneath that creature.
    if original.use_with.is_some()
        && matches!(
            spell.carrier,
            crate::spell::Carrier::Rune { item, .. }
        if item == RUNES.chameleon )
    {
        return Err(UseDisposition::TargetIllegal.into());
    }
    // Preserve `original` for retained payment/replay binding. Only the
    // decoded positional target enters the current physical frame once.
    let position = match original.use_with_position {
        Some(position) => {
            let physical = frame
                .unproject(oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                })
                .ok_or(UseDisposition::TargetIllegal)?;
            Some(SpellTargetPosition {
                x: physical.x,
                y: physical.y,
                floor: physical.floor,
            })
        }
        None => None,
    };
    let caster = runtime
        .read_actor_position(actor)
        .map_err(|_| UseDisposition::Rejected)?;
    if let Some((wire, physical)) = original.use_with_position.zip(position)
        && physical.floor != caster.position().floor
    {
        // Global wire z increases downwards. Use it for both frames before choosing the detail.
        let detail = frame.project(caster.position()).and_then(|actor| {
            RefusalDetail::of_floors(-i32::from(actor.floor), -i32::from(wire.floor))
        });
        return Err(RuneTargetRefusal {
            disposition: UseDisposition::TargetIllegal,
            detail,
        });
    }
    // Crystal 201189f8 Actions::useItemEx checks reach before resolving its target.
    let damage_to_player = selects_player_for_damage(spell);
    if damage_to_player
        && original.use_with.is_none()
        && let (Some(target), Some(profile)) = (position, spell.authored.as_ref())
    {
        use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::PositionRefusal;
        use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::reach_refusal;
        let from = caster.position();
        match reach_refusal(
            profile,
            (from.x, from.y, from.floor),
            (target.x, target.y, target.floor),
        ) {
            Some(PositionRefusal::Range) => return Err(UseDisposition::TooFar.into()),
            Some(PositionRefusal::Spatial) => return Err(UseDisposition::TargetIllegal.into()),
            None => (),
        }
    }
    // Every target below is the caster or stands in its view.
    let entities = runtime.visible_entities_near(caster.position(), RUNE_VIEW_REACH);
    let census = runtime
        .positioned_actors_near(caster.position(), RUNE_VIEW_REACH)
        .map_err(|_| UseDisposition::Rejected)?;
    let intense_healing = matches!(
        spell.carrier,
        crate::spell::Carrier::Rune { item, .. }
    if item == RUNES.intense_healing );
    let heals_player = player_support_rune(spell);
    let entity = |a: ExactActorRef| {
        entities
            .creatures
            .iter()
            .find(|c| c.actor == a)
            .map(|c| EntityRef {
                identity: a.placement_identity(),
                generation: c.generation,
            })
            .or_else(|| {
                (matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item, .. }
                if item == RUNES.paralyze )
                    || heals_player
                    || (intense_healing && a == actor)
                    || (damage_to_player && a != actor))
                    .then(|| entities.players.iter().find(|p| p.actor == a))
                    .flatten()
                    .map(|p| EntityRef {
                        identity: a.placement_identity(),
                        generation: p.generation,
                    })
            })
    };
    let creature = if let Some(wanted) = original.use_with {
        let found = census.iter().find(|(a, p, _)| {
            a.placement_identity() == wanted.identity
                && entity(*a) == Some(wanted)
                && oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees(
                    caster.position(),
                    p.position(),
                )
        });
        Some(
            entity(found.ok_or(UseDisposition::TargetIllegal)?.0)
                .ok_or(UseDisposition::TargetIllegal)?,
        )
    } else if damage_to_player || (heals_player && position.is_some()) {
        let selected = if let Some(p) = position {
            let at = MovementLocalPosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            };
            if !oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees(
                caster.position(),
                at,
            ) {
                return Err(UseDisposition::NoTarget.into());
            }
            runtime
                .current_bottom_actor_on_cell_matching(at, |a| {
                    visible_actor(a)
                        && (a == actor
                            || entity(a).is_some()
                            || entities.npcs.iter().any(|npc| npc.actor == a))
                })
                .map_err(|_| UseDisposition::Rejected)?
        } else {
            Some(actor)
        };
        selected.map(|a| EntityRef {
            identity: a.placement_identity(),
            generation: a.actor_local_generation(),
        })
    } else if spell.needs_target
        && let Some(p) = position
    {
        // Native ordinary casts select the lowest actor id on a tile. Select it before
        // legality filtering and retain its exact generation; never fall through to a sibling.
        census
            .iter()
            .filter(|(a, at, _)| {
                let at = at.position();
                (at.x, at.y, at.floor) == (p.x, p.y, p.floor)
                    && entity(*a).is_some()
                    && oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees(
                        caster.position(),
                        at,
                    )
            })
            .min_by_key(|(a, _, _)| a.actor_local_id())
            .and_then(|(a, _, _)| entity(*a))
    } else {
        None
    };
    if heals_player
        && let Some(selected) = creature
        && !entities.players.iter().any(|player| {
            player.actor.placement_identity() == selected.identity
                && player.generation == selected.generation
        })
    {
        return Err(UseDisposition::TargetIllegal.into());
    }
    if (intense_healing || heals_player) && creature.is_none() {
        return Err(UseDisposition::NoTarget.into());
    }
    let mapped = if spell.needs_target && creature.is_some() {
        SpellTarget::AttackTarget
    } else {
        let at = if let Some(creature) = creature {
            census
                .iter()
                .find(|(a, _, _)| {
                    a.placement_identity() == creature.identity && entity(*a) == Some(creature)
                })
                .map(|(_, at, _)| at.position())
                .ok_or(UseDisposition::TargetIllegal)?
        } else {
            caster.position()
        };
        let physical_position = position.unwrap_or(SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        });
        if spell.needs_target
            && position.is_some()
            && !crate::gameplay_transport::actor_spell::native_combat_cast::direct_companion_spell(
                spell,
            )
        {
            return Err(UseDisposition::NoTarget.into());
        }
        SpellTarget::Position(physical_position)
    };
    Ok((
        mapped,
        LegacyRuneUse {
            original,
            creature,
            fence,
        },
    ))
}

pub fn spell_disposition(disposition: SpellCastDisposition) -> UseDisposition {
    match disposition {
        SpellCastDisposition::Cast => UseDisposition::Committed,
        SpellCastDisposition::CoolingDown => UseDisposition::Exhausted,
        SpellCastDisposition::LevelTooLow
        | SpellCastDisposition::MagicLevelTooLow
        | SpellCastDisposition::NotEnoughMana
        | SpellCastDisposition::NotEnoughSoul
        | SpellCastDisposition::NotAvailable => UseDisposition::RequirementNotMet,
        SpellCastDisposition::TargetRequired => UseDisposition::NoTarget,
        SpellCastDisposition::TargetIllegal => UseDisposition::TargetIllegal,
        SpellCastDisposition::Rejected => UseDisposition::Rejected,
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Source targets retain their wire coordinates for replay and enter the
    /// physical frame in [`target`]. Other Bundles retain legacy receipt binding.
    pub fn with_runtime_floor(&self, mut intent: UseIntent) -> UseIntent {
        if !self
            .host
            .effective_rooms()
            .gate_wire_position()
            .is_some_and(|room| room.pinned_activity_source_room().is_some())
            && let Some(position) = &mut intent.use_with_position
        {
            position.floor = self.host.runtime_floor(position.floor);
        }
        intent
    }

    /// The number of a rune spell on the wire.
    pub fn rune_index(&self, spell: &SpellDefinition) -> Option<NonZeroU32> {
        self.spells
            .spells
            .iter()
            .position(|s| s.key == spell.key)
            .and_then(|i| u32::try_from(i).ok()?.checked_add(1))
            .and_then(NonZeroU32::new)
    }

    pub fn rune_target(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        intent: UseIntent,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<(SpellTarget, LegacyRuneUse), RuneTargetRefusal> {
        let frame = self
            .host
            .wire_position_frame(runtime)
            .ok_or(UseDisposition::Rejected)?;
        let now = self.host.owner_now();
        let staff_access = self.states.staff_world.group(actor) >= 4;
        target(runtime, actor, spell, intent, fence, frame, |target| {
            !states.player_hidden_from(runtime, actor, target, now)
                && (target == actor
                    || staff_access
                    || (!runtime
                        .actor_staff_visibility(target)
                        .is_ok_and(|flags| flags.0)
                        && states.native_actor_invisible(runtime, target, None, now) != Some(true)))
        })
    }

    pub fn reprove_player_rune_tile(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        legacy: &LegacyRuneUse,
    ) -> Result<(), UseDisposition> {
        if legacy.original.use_with.is_none()
            && legacy.original.use_with_position.is_some()
            && (selects_player_for_damage(spell) || player_support_rune(spell))
        {
            if !states.current_cooldown_transport(
                actor,
                legacy.fence.game_session_id,
                legacy.fence.connection_generation.get(),
            ) {
                return Err(UseDisposition::Rejected);
            }
            let (_, current) = self
                .rune_target(
                    runtime,
                    states,
                    actor,
                    spell,
                    legacy.original.clone(),
                    legacy.fence,
                )
                .map_err(|refusal| refusal.disposition)?;
            if current.creature != legacy.creature {
                return Err(UseDisposition::TargetIllegal);
            }
        }
        Ok(())
    }
}

// Deterministic cancellation points on the real native writer. No alternate
// payment/installation implementation exists in the fixture.
#[cfg(any(test, feature = "test-support"))]
pub mod test_faults {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Read {
        Group,
        Corpse,
        Reconnect,
        Tile,
        Rune,
        Caster,
        Expert,
        ItemsBusy,
    }

    #[derive(Default)]
    pub struct ReadPause {
        pub reached: Notify,
        pub resume: Notify,
    }

    thread_local! {
        static READ_PAUSE: RefCell<Option<(Read, Arc<ReadPause>)>> = const { RefCell::new(None) };
    }

    pub fn pause_after(read: Read) -> Arc<ReadPause> {
        let pause = Arc::new(ReadPause::default());
        READ_PAUSE.set(Some((read, Arc::clone(&pause))));
        pause
    }

    pub async fn after_read(read: Read) {
        let pause = READ_PAUSE.with_borrow_mut(|slot| {
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == read) {
                slot.take().map(|(_, pause)| pause)
            } else {
                None
            }
        });
        if let Some(pause) = pause {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }

    thread_local! {
        static TILE_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    thread_local! {
        static GUARDED_TILE_SQL: Cell<u32> = const { Cell::new(0) };
    }

    /// Counts a tile a cast read from the database while it held the Channel guards.
    pub fn count_guarded_tile_sql() {
        GUARDED_TILE_SQL.set(GUARDED_TILE_SQL.get() + 1);
    }

    pub fn take_guarded_tile_sql() -> u32 {
        GUARDED_TILE_SQL.replace(0)
    }

    /// Counts a cast's guarded tile read: answered from its prefetch, or missing from it.
    pub fn count_tile_read(prefetched: bool) {
        let (served, in_place) = TILE_READS.get();
        TILE_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, missing.
    pub fn take_tile_reads() -> (u32, u32) {
        TILE_READS.replace((0, 0))
    }

    thread_local! {
        static PAIR_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    /// Counts a cast's PvP check of one player: answered from its prefetch, or read in place.
    pub fn count_pair_read(prefetched: bool) {
        let (served, in_place) = PAIR_READS.get();
        PAIR_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, in place.
    pub fn take_pair_reads() -> (u32, u32) {
        PAIR_READS.replace((0, 0))
    }

    /// Pauses the first two rune Item reads (revision lookup, cast reservation).
    pub type ReadBarrier = (
        std::sync::atomic::AtomicUsize,
        tokio::sync::Notify,
        tokio::sync::Notify,
    );
    tokio::task_local! {
        pub static RUNE_READ_BARRIER: Arc<ReadBarrier>;
    }

    pub async fn pause_rune_read() {
        if let Ok(barrier) = RUNE_READ_BARRIER.try_with(Arc::clone)
            && barrier.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2
        {
            barrier.1.notify_one();
            barrier.2.notified().await;
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Point {
        BeforeCommit,
        AfterCommit,
    }
    thread_local! {
        static STOP: Cell<Option<Point>> = const { Cell::new(None) };
    }
    pub fn arm(point: Point) {
        STOP.set(Some(point));
    }
    pub fn take(point: Point) -> bool {
        if STOP.get() == Some(point) {
            STOP.set(None);
            true
        } else {
            false
        }
    }
}
