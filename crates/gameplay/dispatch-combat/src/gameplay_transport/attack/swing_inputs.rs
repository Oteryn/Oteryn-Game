//! The stored values a swing is decided from: the channel's proven copies, or one read.
//!
//! These values choose and shape a swing. Each durable write that follows, such as the shot
//! payment or a kill, keeps its own fence and reads its own rows again.

use crate::durability::character_equipment::{EquippedItem, MovementEquipmentSnapshot};
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::owner_watch::proficiency_stamp;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::{
    Rejected, Unavailable,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Note;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{QuiverCopy, TalismanCopy};
use std::sync::Arc;

pub struct SwingInputs {
    /// The state of the copies these values belong to.
    pub note: Note,
    pub worn: Arc<MovementEquipmentSnapshot>,
    pub quiver: Arc<Vec<EquippedItem>>,
    pub talisman: Option<Arc<BountyTalismanSnapshot>>,
    /// The live tracks of the session hold every stored track.
    pub tracked: bool,
    /// The worn equipment was read for this swing, not taken from the copies.
    pub equipment_read: bool,
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// The swing inputs of a session whose copies are proven, without a read when every copy is
    /// held. Otherwise one pass reads and installs them all. `patient` waits for a busy holder
    /// and repeats a read that a writer overtook.
    pub async fn swing_inputs(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        patient: bool,
    ) -> Option<SwingInputs> {
        let content = self.active_generation?.native_gameplay()?;
        let copies = &self.states.owner_copies;
        let (digest, scope, character, note, held) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let digest = runtime.content_pin().server_artifact_digest();
            if content.source_digest() != digest {
                return None;
            }
            pinned_index(&runtime, self.active_generation)?;
            let scope = (
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation(),
            );
            let character = runtime
                .bound_attacker_lease(actor, session)
                .map(|lease| *lease.character_id().as_bytes());
            let note = copies.note(session);
            // Only the connection the copy was read under may use it.
            let held = copies.swing(session).filter(|held| {
                let fence = held.worn.fence();
                (fence.runtime_scope, fence.scope_ownership_generation) == scope
                    && held.worn.equipment().content_digest == digest
                    && states.current_cooldown_transport(
                        actor,
                        session,
                        fence.connection_generation.get(),
                    )
            });
            (digest, scope, character, note, held)
        };
        // The copy proves the stored tracks; their live values must still be installed.
        let proficient = self.proficiency_catalogue.is_none()
            || (held.as_ref().is_some_and(|held| held.proficiency)
                && self
                    .states
                    .proficiencies
                    .lock()
                    .is_ok_and(|sessions| sessions.contains_key(&session)));
        if let Some(held) = held
            && held.talisman.is_some()
            && proficient
        {
            return Some(SwingInputs {
                note,
                worn: held.worn,
                quiver: held.quiver,
                talisman: held.talisman,
                tracked: true,
                equipment_read: false,
            });
        }
        let character = crate::domain::CharacterId::from_bytes(character.ok()?).ok()?;
        let definitions = self
            .proficiency_catalogue
            .as_ref()
            .filter(|_| !proficient)
            .map(|catalogue| Arc::clone(catalogue) as Arc<dyn ProficiencyDefinitions>);
        let weights = NativeItemWeights(content);
        // The combat tick is background work, which waits without a place in the queue. A swing has
        // nothing to work with before this read, so a patient read waits in turn. The loop stays
        // free of a retry closure: the callers' packages cannot prove such a future `Send`.
        let budget = patient.then(|| {
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            )
        });
        let turn = Box::pin(async {
            loop {
                let note = copies.note(session);
                let read = self
                    .root
                    .read_swing_inputs(
                        self.character,
                        self.holder,
                        (character, session),
                        scope,
                        &weights,
                        definitions.clone(),
                    )
                    .await;
                let refusal = match read {
                    // A write during this read makes it old: read again within the budget.
                    Ok(read) if copies.unmoved(note) => return Ok((note, read)),
                    Ok(_) => Unavailable,
                    Err(error) if error.is_holder_unavailable() => Unavailable,
                    Err(_) => Rejected,
                };
                let again = match &budget {
                    Some(budget) => budget.retries_unavailable(refusal).await,
                    None => false,
                };
                if !again {
                    return Err(refusal);
                }
            }
        });
        let (note, read) = if patient {
            crate::durability::DurabilityRoot::with_holder_owner(turn).await
        } else {
            turn.await
        }
        .ok()?;
        drop(budget);
        let worn = Arc::new(copies.worn_read(read.worn));
        if worn.equipment().content_digest != digest {
            return None;
        }
        let quiver = QuiverCopy {
            entries: Arc::new(copies.after_shots(session, read.quiver.entries)),
            slots: worn
                .equipment()
                .items
                .iter()
                .filter(|item| matches!(item.slot, 6 | 10) && weights.is_quiver(&item.definition))
                .map(|item| item.slot)
                .collect(),
            places: Arc::new(read.quiver.places),
        };
        let talisman = read.talisman.map(|read| TalismanCopy {
            snapshot: Arc::new(read.snapshot),
            stamp: read.stamp,
        });
        let proficiency = if let Some(catalogue) = &self.proficiency_catalogue
            && let Some(tracks) = read.proficiency
        {
            let mut sessions = self.states.proficiencies.lock().ok()?;
            // A writer since the read has newer tracks: never put the read ones over them.
            if !copies.unmoved(note) {
                return None;
            }
            let owner = sessions.entry(session).or_default();
            for stored in &tracks {
                if let Some(track) = catalogue.live_track(stored) {
                    owner.install_track(stored.state.item_key().to_owned(), track);
                }
            }
            Some(proficiency_stamp(&tracks))
        } else {
            None
        };
        let inputs = SwingInputs {
            note,
            worn,
            quiver: Arc::clone(&quiver.entries),
            talisman: talisman.as_ref().map(|copy| Arc::clone(&copy.snapshot)),
            tracked: proficient || proficiency.is_some(),
            equipment_read: true,
        };
        copies.install_swing(note, &inputs.worn, quiver, talisman, proficiency);
        Some(inputs)
    }

    /// The Bounty talisman of one attacker, without a read while its copy is proven. A failed
    /// read leaves the swing without it.
    pub async fn swing_talisman(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Arc<BountyTalismanSnapshot>> {
        if self.states.owner_copies.note(session).proven()
            && let Some(inputs) = self.swing_inputs(actor, session, false).await
        {
            let talisman = inputs.talisman?;
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            states.set_elite_bounty(&runtime, session, talisman.elite_race());
            return Some(talisman);
        }
        // Nothing is proven, the session is not active, or another writer was faster.
        self.host
            .bounty_talisman_for_session(session)
            .await
            .ok()
            .map(Arc::new)
    }
}
