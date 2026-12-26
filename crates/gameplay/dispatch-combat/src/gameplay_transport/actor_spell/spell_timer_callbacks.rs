//! Delayed source callbacks read fresh real caster owners before the due owner turn.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
pub mod strikes;

use crate::spell::delayed_execution::{Error, FireReport, NativeAiTimerSource, TimerPayload};
use crate::spell::ordinary_timer::OrdinaryCastBinding;
use crate::spell::{Execution, SpellBook};

#[derive(Clone)]
pub enum DueSource {
    Native(NativeAiTimerSource),
    Ordinary(OrdinaryCastBinding),
}

impl DueSource {
    pub fn caster(&self) -> crate::foundation::ExactActorRef {
        match self {
            Self::Native(s) => s.caster,
            Self::Ordinary(s) => s.caster,
        }
    }
    pub fn attacker(&self) -> crate::foundation::CharacterId {
        match self {
            Self::Native(s) => s.attacker,
            Self::Ordinary(s) => s.attacker,
        }
    }
    pub fn command(&self) -> crate::foundation::CommandRef {
        match self {
            Self::Native(s) => s.command,
            Self::Ordinary(s) => s.command,
        }
    }
    pub fn active(&self, book: &SpellBook, runtime: &crate::foundation::ChannelRuntimeV1) -> bool {
        match self {
            Self::Native(s) => active_profile(book, s),
            Self::Ordinary(s) => s.active(book, runtime),
        }
    }
    pub fn same_source(&self, other: &Self) -> bool {
        if self.caster() != other.caster()
            || self.attacker() != other.attacker()
            || self.command() != other.command()
        {
            return false;
        }
        match (self, other) {
            (Self::Native(a), Self::Native(b)) => a.spell.spell() == b.spell.spell(),
            (Self::Ordinary(a), Self::Ordinary(b)) => {
                a.source == b.source
                    && a.content_digest == b.content_digest
                    && a.parent_binding == b.parent_binding
            }
            _ => false,
        }
    }
    pub fn matches_payload(&self, payload: &TimerPayload) -> bool {
        let binding = payload.binding();
        if self.caster() != binding.caster
            || self.attacker() != binding.attacker
            || self.command() != binding.command
        {
            return false;
        }
        match (self, payload) {
            (
                Self::Native(source),
                TimerPayload::Strike(crate::spell::delayed_execution::SavedStrike {
                    binding: saved,
                    ..
                }),
            ) => source.spell.spell() == saved.spell.spell(),
            (Self::Native(source), TimerPayload::NativeOwnerEffect(saved)) => {
                source.spell.spell() == saved.binding.spell.spell()
            }
            (Self::Ordinary(source), TimerPayload::OrdinaryCombat(saved)) => {
                source.source == saved.binding.source
                    && source.content_digest == saved.binding.content_digest
                    && source.parent_binding == saved.binding.parent_binding
            }
            _ => false,
        }
    }
}

pub struct QualifiedCaster {
    pub source: DueSource,
    pub lease: u64,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

pub fn active_profile(book: &SpellBook, source: &NativeAiTimerSource) -> bool {
    let mut index = 1u32;
    while let Some(number) = std::num::NonZeroU32::new(index) {
        let Some((spell, active)) = book.source_indexed(number) else {
            return false;
        };
        if active
            && matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()==source.spell.spell())
        {
            return true;
        }
        let Some(next) = index.checked_add(1) else {
            return false;
        };
        index = next;
    }
    false
}

/// Constructed only from this Channel's actual committed timer lane while its
/// physical/state locks are held. No client or saved value can construct SQL authority.
pub struct DueEvidence<'a> {
    pub runtime: &'a crate::foundation::ChannelRuntimeV1,
    pub timer: &'a crate::spell::delayed_execution::SpellTimerOwner,
    pub saved: &'a crate::spell::ordinary_timer::SavedOrdinaryCombat,
    pub lease: u64,
    pub now: crate::foundation::owner_timer::SemanticTimeMicros,
    pub spell: crate::durability::item_mint::TypedDefinitionRef,
}

impl crate::durability::spell_item_transaction::due_read_seal::Sealed for DueEvidence<'_> {}

impl crate::durability::spell_item_transaction::CommittedSpellDueEvidence for DueEvidence<'_> {
    fn command(&self) -> crate::foundation::CommandRef {
        self.saved.binding.command
    }
    fn caster_placement_identity(&self) -> [u8; 16] {
        self.saved.binding.caster.placement_identity()
    }
    fn spell(&self) -> &crate::durability::item_mint::TypedDefinitionRef {
        &self.spell
    }
    fn content_digest(&self) -> [u8; 32] {
        self.saved.binding.content_digest
    }
    fn verify_current_retained_source(&self) -> Result<(), &'static str> {
        if !self
            .timer
            .contains_due_ordinary_source(self.runtime, self.saved, self.now)
            || !self.saved.current_target(self.runtime)
        {
            return Err("current committed timer source missing");
        }
        match self.runtime.retained_spell_batch(
            self.saved.binding.caster,
            self.saved.binding.attacker,
            self.lease,
            self.saved.binding.command,
        ) {
            Ok(Some(original)) if original.binding == self.saved.binding.parent_binding => Ok(()),
            // The bounded physical history may have evicted this original command.
            // The actual installed lane and independently verified committed SQL
            // cost receipt remain required; this branch never issues authority alone.
            Err(crate::spell::combat_batch::Error::StaleCommand) => Ok(()),
            _ => Err("original physical source history conflicts"),
        }
    }
}

pub fn validate_numeric_predecessor(
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    saved: &crate::spell::ordinary_timer::SavedOrdinaryCombat,
) -> Result<(), Error> {
    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
    let state = states
        .get(
            runtime,
            saved.binding.caster,
            saved.binding.command.game_session_id(),
        )
        .ok_or(Error::StaleOwner)?;
    resolved
        .magnitude
        .validate_current_with_lookup(
            runtime,
            state,
            resolved.owned.magnitude().ok_or(Error::InvalidPayload)?,
            &|actor| {
                states
                    .actors
                    .iter()
                    .find(|(exact, session, _)| {
                        *exact == actor && states.get(runtime, *exact, *session).is_some()
                    })
                    .map(|(_, _, state)| state)
            },
        )
        .map_err(|_| Error::StaleOwner)
}

// The due-callback owner proof needs the live runtime, both state maps, the book, the
// qualified casters, the semantic time and both loaded catalogues as separate inputs.
#[allow(clippy::too_many_arguments)]
pub fn apply_due_under_current_owners(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    attack: &mut oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
    book: &SpellBook,
    casters: &[QualifiedCaster],
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    content: &crate::content::native_gameplay::NativeGameplayState,
    catalogue: &crate::content::charm_source::CanonicalCharmCatalogue,
) -> Result<FireReport, Error> {
    // Both physical/state locks stayed held across every fenced SQL owner read.
    // Each due callback independently compares the exact active source again.
    let proofs = states
        .spell_timers
        .as_ref()
        .map(|timer| {
            timer.due_ordinary_payloads(
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            )
        })
        .unwrap_or_default();
    // Stale exact targets are cancelled by the current lane below. Their visual
    // holds have no applied physical receipt and are released in this same turn.
    for saved in proofs.iter().filter(|saved| !saved.current_target(runtime)) {
        if let (Some(resolved), Some(outbox)) = (&saved.resolved, states.presentations.as_mut()) {
            outbox.release_definitely_uncommitted(&resolved.presentation);
        }
    }
    let strikes = states
        .spell_timers
        .as_ref()
        .map(|timer| {
            timer.due_strikes(
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            )
        })
        .unwrap_or_default();
    for saved in strikes.iter().filter(|s| {
        runtime
            .player_control_facts(s.binding.caster, s.binding.command.game_session_id())
            .is_err()
    }) {
        if let (Some(resolved), Some(outbox)) = (&saved.resolved, states.presentations.as_mut()) {
            outbox.release_definitely_uncommitted(&resolved.presentation);
        }
    }
    let stamp = runtime.issue_owner_work().map_err(|_| Error::StaleOwner)?;
    let Some(mut timer) = states.spell_timers.take() else {
        return Ok(FireReport::default());
    };
    struct Clock(crate::foundation::owner_timer::SemanticTimeMicros);
    impl crate::foundation::owner_timer::OwnerClock for Clock {
        fn now(&self) -> crate::foundation::owner_timer::SemanticTimeMicros {
            self.0
        }
    }
    let mut context = crate::gameplay_transport::actor_spell::owner_commit::DueCharmCommit {
        states,
        attack,
        content,
        catalogue,
    };
    let report = timer.fire_one_due_current_with_context(
        runtime,
        &Clock(crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get())),
        stamp,
        &mut context,
        |runtime, context, payload, occurrence, due, _| {
            let states = &*context.states;
            let binding = payload.binding();
            let current = casters
                .iter()
                .find(|c| c.source.matches_payload(payload))
                .ok_or(Error::StaleOwner)?;
            if !current.source.active(book, runtime)
                || runtime
                    .player_control_facts(binding.caster, binding.command.game_session_id())
                    .is_err()
                || states
                    .get(runtime, binding.caster, binding.command.game_session_id())
                    .is_none()
            {
                return Err(Error::StaleOwner);
            }
            let effect = match payload {
                TimerPayload::Strike(saved) => {
                    strikes::validate_numeric(runtime, states, saved)?;
                    return Ok(saved
                        .resolved
                        .as_ref()
                        .ok_or(Error::InvalidPayload)?
                        .batch
                        .clone());
                }
                TimerPayload::NativeOwnerEffect(saved) => saved.at_due(due)?,
                TimerPayload::OrdinaryCombat(saved) => {
                    let deadline = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        saved
                            .binding
                            .cast_at
                            .get()
                            .checked_add(saved.delay_ms.checked_mul(1000).ok_or(Error::Bounds)?)
                            .ok_or(Error::Bounds)?,
                    );
                    saved.validate(occurrence, deadline)?;
                    if due < deadline || !saved.current_target(runtime) {
                        return Err(Error::StaleOwner);
                    }
                    validate_numeric_predecessor(runtime, states, saved)?;
                    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                    if resolved.batch.current_lease_generation != current.lease {
                        return Err(Error::StaleOwner);
                    }
                    states
                        .presentations
                        .as_ref()
                        .ok_or(Error::InvalidPayload)?
                        .validate_prepared(runtime, &resolved.presentation, &resolved.batch)
                        .map_err(|_| Error::StaleOwner)?;
                    return Ok(resolved.batch.clone());
                }
                _ => return Err(Error::InvalidPayload),
            };
            Ok(crate::spell::combat_batch::OwnerCombatBatch {
                caster: binding.caster,
                attacker: binding.attacker,
                current_lease_generation: current.lease,
                command: binding.command,
                occurrence: (*binding.occurrence).clone().into(),
                binding: binding.parent_binding.clone(),
                anchor: None,
                now_us: Some(
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(due.get()),
                ),
                now_ms: due.get() / 1000,
                effects: vec![effect],
                deferred: None,
            })
        },
    );
    states.spell_timers = Some(timer);
    let report = report?;
    for receipt in &report.receipts {
        if let Some(resolved) = strikes
            .iter()
            .find(|s| s.binding.command == receipt.occurrence.command)
            .and_then(|s| s.resolved.as_ref())
        {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidPayload)?
                .install_preflighted(
                    (*resolved.presentation).clone(),
                    &receipt.batch,
                    resolved.magnitude.analyser_element(),
                );
        }
        if let Some(resolved) = proofs
            .iter()
            .find(|saved| {
                saved.binding.command == receipt.occurrence.command
                    && saved.phase == receipt.occurrence.phase
            })
            .and_then(|saved| saved.resolved.as_ref())
        {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidPayload)?
                .install_preflighted(
                    (*resolved.presentation).clone(),
                    &receipt.batch,
                    resolved.magnitude.analyser_element(),
                );
        }
    }
    Ok(report)
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// The one real timer lane consumes callbacks exactly once. Native and ordinary
    /// sources remain distinct; no saved timer value provides live lease authority.
    pub async fn drain_native_ai_timers(&self) -> Result<FireReport, Error> {
        self.root
            .with_background_operation(self.host.drain_native_ai_timer_unit())
            .await
    }
}
